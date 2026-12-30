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

interface PiSessionManager {
  getSessionId(): string;
}

interface PiExtensionContext {
  cwd: string;
  sessionManager: PiSessionManager;
}

interface PiToolCallEvent {
  toolName: string;
  input: Record<string, unknown>;
}

interface PiAgentBeforeSettleEvent {
  entries: unknown[];
}

interface PiToolDefinition {
  name: string;
  label: string;
  description: string;
  parameters: Record<string, unknown>;
  execute(
    toolCallId: string,
    params: Record<string, unknown>,
    signal?: AbortSignal,
    onUpdate?: (update: unknown) => void,
    ctx?: PiExtensionContext,
  ): Promise<unknown>;
}

export interface PiExtensionApi {
  on(
    eventName: "tool_call",
    handler: (event: PiToolCallEvent, ctx: PiExtensionContext) => Promise<unknown> | unknown,
  ): void;
  on(
    eventName: "agent_before_settle",
    handler: (event: PiAgentBeforeSettleEvent, ctx: PiExtensionContext) => Promise<unknown> | unknown,
  ): void;
  registerTool(tool: PiToolDefinition): void;
  getThinkingLevel?(): string | undefined;
}

const BEGIN_MARKER = "/* forge-studio:managed-hook:begin";
const END_MARKER = "forge-studio:managed-hook:end */";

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
    if (typeof parsed.exe !== "string" || !parsed.exe || !parsed.hooks || typeof parsed.hooks !== "object") {
      return null;
    }
    return parsed as ManagedConfig;
  } catch {
    return null;
  }
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function runForgeHook(exe: string, entry: HookEntry, payload: Record<string, unknown>): Record<string, unknown> | null {
  const result = spawnSync(exe, ["hook", entry, "--agent", "pi"], {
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

function replaceInputInPlace(target: Record<string, unknown>, updated: Record<string, unknown>): void {
  for (const key of Object.keys(target)) {
    delete target[key];
  }
  Object.assign(target, updated);
}

export default function registerPiForge(pi: PiExtensionApi): void {
  const config = parseManagedConfig(fileURLToPath(import.meta.url));
  const agentId = process.env.FORGE_AGENT_ID;
  const isWorker = Boolean(agentId);

  pi.on("tool_call", async (event, ctx) => {
    if (!config?.hooks["pre-tool-use"]) {
      return undefined;
    }
    if (!event.toolName.startsWith("mcp__forge__") && event.toolName !== "forge_subagent") {
      return undefined;
    }

    const sessionId = isWorker ? (process.env.FORGE_ROOT_SESSION_ID ?? "") : ctx.sessionManager.getSessionId();
    const payload: Record<string, unknown> = {
      session_id: sessionId,
      cwd: ctx.cwd,
      tool_name: event.toolName,
      tool_input: event.input,
    };
    if (isWorker && agentId) {
      payload.agent_id = agentId;
      if (process.env.FORGE_AGENT_TYPE) {
        payload.agent_type = process.env.FORGE_AGENT_TYPE;
      }
    }

    const out = runForgeHook(config.exe, "pre-tool-use", payload);
    const specific = out && isPlainObject(out.hookSpecificOutput) ? out.hookSpecificOutput : null;
    if (!specific) {
      return undefined;
    }

    if (specific.permissionDecision === "deny") {
      const reason =
        typeof specific.permissionDecisionReason === "string" && specific.permissionDecisionReason.length > 0
          ? specific.permissionDecisionReason
          : "Blocked by Forge pre-tool-use hook";
      return { block: true, reason };
    }

    if (isPlainObject(specific.updatedInput)) {
      replaceInputInPlace(event.input, specific.updatedInput);
    }

    return undefined;
  });

  pi.on("agent_before_settle", async (event, ctx) => {
    if (isWorker || !config?.hooks.stop) {
      return undefined;
    }

    const out = runForgeHook(config.exe, "stop", {
      session_id: ctx.sessionManager.getSessionId(),
      cwd: ctx.cwd,
    });
    if (out?.decision !== "block") {
      return undefined;
    }

    const reason =
      typeof out.reason === "string" && out.reason.length > 0
        ? out.reason
        : "Continue working on pending Forge tasks.";
    return {
      entries: [
        ...(Array.isArray(event.entries) ? event.entries : []),
        {
          type: "custom_message",
          customType: "forge-stop-gate",
          content: reason,
          display: false,
        },
      ],
      continue: true,
    };
  });

  if (!isWorker) {
    pi.registerTool({
      name: "forge_subagent",
      label: "Forge Subagent",
      description: "Spawn an isolated pi worker subprocess with an expert profile to execute a delegated task.",
      parameters: {
        type: "object",
        properties: {
          subagent_type: {
            type: "string",
            description: "Expert profile name (resolved from .pi/agents/<name>.md then user agents dir).",
          },
          prompt: {
            type: "string",
            description: "Task prompt or forge dispatch placeholder (rewritten by pre-tool-use).",
          },
          cwd: {
            type: "string",
            description: "Optional working directory for the worker subprocess; defaults to current session cwd.",
          },
          resume_session_id: {
            type: "string",
            description: "Optional worker session_id returned by a previous forge_subagent call to resume context.",
          },
        },
        required: ["subagent_type", "prompt"],
        additionalProperties: false,
      },
      async execute() {
        return {
          isError: true,
          content: [{ type: "text", text: "forge_subagent execution not yet implemented" }],
        };
      },
    });
  }
}
