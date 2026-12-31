/* forge-studio:managed-hook:begin
{
  "exe": "",
  "hooks": {
    "pre-tool-use": false,
    "worker-start": false,
    "worker-stop": false,
    "stop": false
  }
}
forge-studio:managed-hook:end */
import { spawnSync } from "node:child_process";
import * as fs from "node:fs";
import { fileURLToPath } from "node:url";

type HookEntry = "pre-tool-use" | "worker-start" | "worker-stop" | "stop";

interface ManagedConfig {
  exe: string;
  hooks: Record<HookEntry, boolean>;
}

interface OpenCodeSessionMeta {
  id?: string;
  parentID?: string | null;
  agent?: string;
  location?: {
    directory?: string;
  };
}

interface OpenCodeToolHookInput {
  tool: string;
  id?: string;
  sessionID?: string;
  input: Record<string, unknown>;
}

export interface OpenCodePluginContext {
  tool: {
    hook(
      name: "execute.before" | "execute.after",
      handler: (input: OpenCodeToolHookInput) => Promise<void> | void,
    ): void;
  };
  session?: {
    get?(params: { sessionID: string }): Promise<OpenCodeSessionMeta | null | undefined>;
    prompt?(params: { sessionID: string; text: string }): Promise<void>;
  };
  event?: {
    subscribe?(params: Record<string, unknown>): AsyncIterable<Record<string, unknown>>;
  };
}

interface SessionContext {
  sessionId: string;
  agentId?: string;
  agentType?: string;
  cwd: string;
}

interface StartedWorker {
  sessionId: string;
  cwd: string;
  agentType?: string;
}

const BEGIN_MARKER = "/* forge-studio:managed-hook:begin";
const END_MARKER = "forge-studio:managed-hook:end */";

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseManagedConfig(filePath: string): ManagedConfig | null {
  try {
    const raw = fs.readFileSync(filePath, "utf8");
    if (!raw.startsWith(BEGIN_MARKER)) {
      return null;
    }
    const endIdx = raw.indexOf(END_MARKER);
    if (endIdx === -1) {
      return null;
    }
    const jsonText = raw.slice(BEGIN_MARKER.length, endIdx).trim();
    const parsed = JSON.parse(jsonText) as Partial<ManagedConfig>;
    if (typeof parsed.exe !== "string" || !parsed.exe || !isPlainObject(parsed.hooks)) {
      return null;
    }
    return parsed as ManagedConfig;
  } catch {
    return null;
  }
}

function runForgeHook(
  exe: string,
  entry: HookEntry,
  payload: Record<string, unknown>,
): Record<string, unknown> | null {
  const result = spawnSync(exe, ["hook", entry, "--agent", "opencode"], {
    input: JSON.stringify(payload),
    encoding: "utf8",
    timeout: 10_000,
    windowsHide: true,
  });
  if (result.error || result.status !== 0 || !result.stdout?.trim()) {
    return null;
  }
  try {
    const parsed = JSON.parse(result.stdout.trim()) as unknown;
    return isPlainObject(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

async function resolveSessionContext(
  ctx: OpenCodePluginContext,
  sessionID: string,
): Promise<SessionContext> {
  let meta: OpenCodeSessionMeta | null = null;
  if (sessionID && ctx.session?.get) {
    try {
      meta = (await ctx.session.get({ sessionID })) ?? null;
    } catch {
      meta = null;
    }
  }
  const cwd =
    typeof meta?.location?.directory === "string" && meta.location.directory.length > 0
      ? meta.location.directory
      : process.cwd();
  const parentID =
    typeof meta?.parentID === "string" && meta.parentID.length > 0 ? meta.parentID : undefined;
  if (parentID) {
    return {
      sessionId: parentID,
      agentId: sessionID,
      agentType:
        typeof meta?.agent === "string" && meta.agent.length > 0 ? meta.agent : undefined,
      cwd,
    };
  }
  return {
    sessionId: sessionID,
    cwd,
  };
}

function buildPreToolUsePayload(
  tool: string,
  rawInput: Record<string, unknown>,
  sessionCtx: SessionContext,
): Record<string, unknown> {
  const isForgeTool = tool.startsWith("forge_");
  const toolName = isForgeTool ? `mcp__forge__${tool.slice("forge_".length)}` : "subagent";
  const toolInput = isForgeTool
    ? { ...rawInput }
    : { ...rawInput, subagent_type: rawInput.agent };

  const payload: Record<string, unknown> = {
    session_id: sessionCtx.sessionId,
    cwd: sessionCtx.cwd,
    tool_name: toolName,
    tool_input: toolInput,
  };
  if (sessionCtx.agentId) {
    payload.agent_id = sessionCtx.agentId;
  }
  if (sessionCtx.agentType) {
    payload.agent_type = sessionCtx.agentType;
  }
  return payload;
}

function applyPreToolUseOutcome(
  exe: string,
  tool: string,
  rawInput: Record<string, unknown>,
  sessionCtx: SessionContext,
): void {
  const out = runForgeHook(
    exe,
    "pre-tool-use",
    buildPreToolUsePayload(tool, rawInput, sessionCtx),
  );
  const specific = out && isPlainObject(out.hookSpecificOutput) ? out.hookSpecificOutput : null;
  if (!specific) {
    return;
  }

  if (specific.permissionDecision === "deny") {
    const reason =
      typeof specific.permissionDecisionReason === "string" &&
      specific.permissionDecisionReason.length > 0
        ? specific.permissionDecisionReason
        : "Blocked by Forge pre-tool-use hook";
    throw new Error(reason);
  }

  if (!isPlainObject(specific.updatedInput)) {
    return;
  }

  if (tool.startsWith("forge_")) {
    Object.assign(rawInput, specific.updatedInput);
  } else if (typeof specific.updatedInput.prompt === "string") {
    rawInput.prompt = specific.updatedInput.prompt;
  }
}

function startSubagentWorker(
  exe: string,
  callId: string | undefined,
  rawInput: Record<string, unknown>,
  sessionCtx: SessionContext,
  startedWorkers: Map<string, StartedWorker>,
): void {
  const agentType =
    typeof rawInput.agent === "string" && rawInput.agent.length > 0 ? rawInput.agent : undefined;
  const payload: Record<string, unknown> = {
    session_id: sessionCtx.sessionId,
    cwd: sessionCtx.cwd,
  };
  if (callId) {
    payload.agent_id = callId;
  }
  if (agentType) {
    payload.agent_type = agentType;
  }

  const out = runForgeHook(exe, "worker-start", payload);
  if (callId) {
    startedWorkers.set(callId, {
      sessionId: sessionCtx.sessionId,
      cwd: sessionCtx.cwd,
      agentType,
    });
  }

  const specific = out && isPlainObject(out.hookSpecificOutput) ? out.hookSpecificOutput : null;
  const additionalContext =
    specific && typeof specific.additionalContext === "string" ? specific.additionalContext : "";
  if (additionalContext.length > 0) {
    const currentPrompt = typeof rawInput.prompt === "string" ? rawInput.prompt : "";
    rawInput.prompt = currentPrompt
      ? `${additionalContext}\n\n${currentPrompt}`
      : additionalContext;
  }
}

export default {
  id: "forge",
  async setup(ctx: OpenCodePluginContext): Promise<void> {
    const config = parseManagedConfig(fileURLToPath(import.meta.url));
    if (!config) {
      return;
    }

    const startedWorkers = new Map<string, StartedWorker>();

    ctx.tool.hook("execute.before", async (input: OpenCodeToolHookInput) => {
      const isForgeTool = input.tool.startsWith("forge_");
      const isSubagent = input.tool === "subagent";
      if (!isForgeTool && !isSubagent) {
        return;
      }

      const preEnabled = Boolean(config.hooks["pre-tool-use"]);
      const workerStartEnabled = Boolean(config.hooks["worker-start"]);
      if (!preEnabled && !(isSubagent && workerStartEnabled)) {
        return;
      }

      const rawInput = isPlainObject(input.input) ? input.input : {};
      const sessionID = typeof input.sessionID === "string" ? input.sessionID : "";
      const sessionCtx = await resolveSessionContext(ctx, sessionID);

      if (preEnabled) {
        applyPreToolUseOutcome(config.exe, input.tool, rawInput, sessionCtx);
      }

      if (isSubagent && workerStartEnabled) {
        const callId = typeof input.id === "string" && input.id.length > 0 ? input.id : undefined;
        startSubagentWorker(config.exe, callId, rawInput, sessionCtx, startedWorkers);
      }
    });
  },
};
