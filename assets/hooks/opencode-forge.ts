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
  result?: unknown;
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

interface PendingBackgroundWorker {
  callId: string;
  worker: StartedWorker;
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

async function fetchSessionMeta(
  ctx: OpenCodePluginContext,
  sessionID: string,
): Promise<OpenCodeSessionMeta | null> {
  if (!sessionID || !ctx.session?.get) {
    return null;
  }
  try {
    return (await ctx.session.get({ sessionID })) ?? null;
  } catch {
    return null;
  }
}

function resolveCwd(meta: OpenCodeSessionMeta | null): string {
  return typeof meta?.location?.directory === "string" && meta.location.directory.length > 0
    ? meta.location.directory
    : process.cwd();
}

async function resolveSessionContext(
  ctx: OpenCodePluginContext,
  sessionID: string,
): Promise<SessionContext> {
  const meta = await fetchSessionMeta(ctx, sessionID);
  const cwd = resolveCwd(meta);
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

function stopSubagentWorker(exe: string, callId: string, worker: StartedWorker): void {
  const payload: Record<string, unknown> = {
    session_id: worker.sessionId,
    cwd: worker.cwd,
    agent_id: callId,
  };
  if (worker.agentType) {
    payload.agent_type = worker.agentType;
  }

  const out = runForgeHook(exe, "worker-stop", payload);
  if (out?.decision === "block") {
    runForgeHook(exe, "worker-stop", payload);
  }
}

function readRunningSessionId(candidate: unknown): string {
  if (!isPlainObject(candidate)) {
    return "";
  }
  if (
    candidate.status === "running" &&
    typeof candidate.sessionID === "string" &&
    candidate.sessionID.length > 0
  ) {
    return candidate.sessionID;
  }
  return "";
}

function extractBackgroundSubagentSessionId(input: OpenCodeToolHookInput): string {
  if (!isPlainObject(input.result)) {
    return "";
  }
  return (
    readRunningSessionId(input.result.metadata) || readRunningSessionId(input.result.output)
  );
}

function extractEventSessionId(ev: Record<string, unknown>): string {
  if (typeof ev.sessionID === "string" && ev.sessionID.length > 0) {
    return ev.sessionID;
  }
  if (
    isPlainObject(ev.data) &&
    typeof ev.data.sessionID === "string" &&
    ev.data.sessionID.length > 0
  ) {
    return ev.data.sessionID;
  }
  if (
    isPlainObject(ev.properties) &&
    typeof ev.properties.sessionID === "string" &&
    ev.properties.sessionID.length > 0
  ) {
    return ev.properties.sessionID;
  }
  if (
    isPlainObject(ev.durable) &&
    typeof ev.durable.aggregateID === "string" &&
    ev.durable.aggregateID.length > 0
  ) {
    return ev.durable.aggregateID;
  }
  return "";
}

function isWorkerTerminalEvent(type: unknown): boolean {
  return (
    type === "session.execution.succeeded" ||
    type === "session.execution.failed" ||
    type === "session.execution.aborted" ||
    type === "session.execution.cancelled"
  );
}

async function handleEvent(
  ctx: OpenCodePluginContext,
  config: ManagedConfig,
  ev: Record<string, unknown>,
  pendingBackgroundWorkers: Map<string, PendingBackgroundWorker>,
): Promise<void> {
  if (!isWorkerTerminalEvent(ev.type)) {
    return;
  }
  const sessionID = extractEventSessionId(ev);
  if (!sessionID) {
    return;
  }
  const pending = pendingBackgroundWorkers.get(sessionID);
  if (pending) {
    pendingBackgroundWorkers.delete(sessionID);
    if (config.hooks["worker-stop"]) {
      stopSubagentWorker(config.exe, pending.callId, pending.worker);
    }
    return;
  }
  if (!config.hooks.stop || ev.type !== "session.execution.succeeded") {
    return;
  }
  const meta = await fetchSessionMeta(ctx, sessionID);
  if (meta?.parentID) {
    return;
  }
  const out = runForgeHook(config.exe, "stop", {
    session_id: sessionID,
    cwd: resolveCwd(meta),
  });
  if (out?.decision === "block" && typeof out.reason === "string" && out.reason.length > 0) {
    await ctx.session?.prompt?.({ sessionID, text: out.reason });
  }
}

async function consumeEvents(
  ctx: OpenCodePluginContext,
  config: ManagedConfig,
  pendingBackgroundWorkers: Map<string, PendingBackgroundWorker>,
): Promise<void> {
  if (!ctx.event?.subscribe) {
    return;
  }
  try {
    for await (const ev of ctx.event.subscribe({})) {
      if (!isPlainObject(ev)) {
        continue;
      }
      try {
        await handleEvent(ctx, config, ev, pendingBackgroundWorkers);
      } catch {
      }
    }
  } catch {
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
    const pendingBackgroundWorkers = new Map<string, PendingBackgroundWorker>();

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

    ctx.tool.hook("execute.after", (input: OpenCodeToolHookInput) => {
      if (input.tool !== "subagent") {
        return;
      }
      const callId = typeof input.id === "string" && input.id.length > 0 ? input.id : undefined;
      if (!callId) {
        return;
      }
      const worker = startedWorkers.get(callId);
      if (!worker) {
        return;
      }
      startedWorkers.delete(callId);

      if (!config.hooks["worker-stop"]) {
        return;
      }
      const childSessionID = extractBackgroundSubagentSessionId(input);
      if (childSessionID) {
        pendingBackgroundWorkers.set(childSessionID, { callId, worker });
        return;
      }
      stopSubagentWorker(config.exe, callId, worker);
    });

    if ((config.hooks.stop || config.hooks["worker-stop"]) && ctx.event?.subscribe) {
      void consumeEvents(ctx, config, pendingBackgroundWorkers);
    }
  },
};
