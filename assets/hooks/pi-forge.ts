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
import { spawn, spawnSync } from "node:child_process";
import * as crypto from "node:crypto";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { fileURLToPath } from "node:url";

type HookEntry = "pre-tool-use" | "worker-start" | "worker-stop" | "stop";

interface ManagedConfig {
  exe: string;
  hooks: Record<HookEntry, boolean>;
}

interface PiSessionManager {
  getSessionId(): string;
}

interface PiModelRef {
  provider?: string;
  id?: string;
}

interface PiExtensionContext {
  cwd: string;
  sessionManager: PiSessionManager;
  model?: PiModelRef | string;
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

interface ExpertProfile {
  tools: string[];
  model?: string;
  body: string;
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
const PI_BUILTIN_TOOLS = new Set(["read", "grep", "find", "ls", "edit", "write", "bash"]);
const PROMPT_FILE_THRESHOLD_BYTES = 16_384;
const STDERR_TAIL_MAX_BYTES = 4096;
const SUBAGENT_TYPE_RE = /^[a-zA-Z0-9._-]+$/;
const RESUME_SESSION_ID_RE = /^[a-zA-Z0-9_-]{1,128}$/;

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

function stripQuotes(value: string): string {
  const trimmed = value.trim();
  if (
    (trimmed.startsWith('"') && trimmed.endsWith('"')) ||
    (trimmed.startsWith("'") && trimmed.endsWith("'"))
  ) {
    return trimmed.slice(1, -1).trim();
  }
  return trimmed;
}

function parseToolTokens(raw: string): string[] {
  const trimmed = raw.trim();
  if (!trimmed) {
    return [];
  }
  const inner =
    trimmed.startsWith("[") && trimmed.endsWith("]") ? trimmed.slice(1, -1) : trimmed;
  return inner
    .split(",")
    .map((item) => stripQuotes(item))
    .filter((item) => item.length > 0);
}

function parseExpertProfile(raw: string): ExpertProfile {
  const content = raw.startsWith("\uFEFF") ? raw.slice(1) : raw;
  const match = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n([\s\S]*))?$/.exec(content);
  if (!match) {
    return { tools: [], body: content.trim() };
  }

  const frontmatter = match[1];
  const body = (match[2] ?? "").trim();
  const lines = frontmatter.split(/\r?\n/);
  const tools: string[] = [];
  let model: string | undefined;
  let collectingToolsList = false;

  for (const line of lines) {
    if (collectingToolsList) {
      const listMatch = /^\s*-\s+(.+)$/.exec(line);
      if (listMatch) {
        tools.push(...parseToolTokens(listMatch[1]));
        continue;
      }
      if (line.trim().length > 0) {
        collectingToolsList = false;
      }
    }

    const kvMatch = /^([A-Za-z0-9_-]+)\s*:\s*(.*)$/.exec(line);
    if (!kvMatch) {
      continue;
    }
    const key = kvMatch[1].trim();
    const val = kvMatch[2].trim();
    if (key === "tools") {
      if (val.length === 0) {
        collectingToolsList = true;
      } else {
        tools.push(...parseToolTokens(val));
      }
    } else if (key === "model" && val.length > 0) {
      model = stripQuotes(val);
    }
  }

  return { tools, model, body };
}

function resolveHomeDir(): string {
  if (process.platform === "win32") {
    return process.env.USERPROFILE?.trim() || process.env.HOME?.trim() || os.homedir();
  }
  return process.env.HOME?.trim() || os.homedir();
}

function resolveExpertProfilePath(
  subagentType: string,
  effectiveCwd: string,
): { foundPath: string | null; probedPaths: string[] } {
  const fileName = `${subagentType}.md`;
  const candidates = [path.join(effectiveCwd, ".pi", "agents", fileName)];
  const envAgentDir = process.env.PI_CODING_AGENT_DIR?.trim();
  if (envAgentDir) {
    candidates.push(path.join(envAgentDir, "agents", fileName));
  }
  const defaultUserPath = path.join(resolveHomeDir(), ".pi", "agent", "agents", fileName);
  if (!candidates.includes(defaultUserPath)) {
    candidates.push(defaultUserPath);
  }

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return { foundPath: candidate, probedPaths: candidates };
    }
  }
  return { foundPath: null, probedPaths: candidates };
}

function buildSubagentTools(tools: string[]): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  let hasForgeMcp = false;
  for (const tool of tools) {
    if (tool.startsWith("mcp__forge__")) {
      hasForgeMcp = true;
    } else if (PI_BUILTIN_TOOLS.has(tool) && !seen.has(tool)) {
      seen.add(tool);
      result.push(tool);
    }
  }
  if (hasForgeMcp) {
    result.push("mcp__forge__*");
  }
  return result;
}

function resolveEffectiveModel(
  expertModel: string | undefined,
  ctxModel: PiModelRef | string | undefined,
): string | undefined {
  if (expertModel && expertModel.length > 0) {
    return expertModel;
  }
  if (!ctxModel) {
    return undefined;
  }
  if (typeof ctxModel === "string") {
    const trimmed = ctxModel.trim();
    return trimmed.length > 0 ? trimmed : undefined;
  }
  if (ctxModel.provider && ctxModel.id) {
    return `${ctxModel.provider}/${ctxModel.id}`;
  }
  return ctxModel.id || undefined;
}

function resolveSessionDir(): string {
  const baseDir = process.env.PI_CODING_AGENT_DIR?.trim() || path.join(resolveHomeDir(), ".pi", "agent");
  const sessionDir = path.join(baseDir, "sessions", "forge-subagents");
  fs.mkdirSync(sessionDir, { recursive: true });
  return sessionDir;
}

function appendStderrTail(current: string, chunk: string): string {
  const combined = current + chunk;
  const buf = Buffer.from(combined, "utf8");
  if (buf.byteLength <= STDERR_TAIL_MAX_BYTES) {
    return combined;
  }
  return buf.subarray(buf.byteLength - STDERR_TAIL_MAX_BYTES).toString("utf8");
}

function extractAssistantText(message: unknown): string | null {
  if (!isPlainObject(message) || message.role !== "assistant") {
    return null;
  }
  if (typeof message.content === "string") {
    return message.content;
  }
  if (!Array.isArray(message.content)) {
    return null;
  }
  const texts = message.content
    .filter((block): block is Record<string, unknown> => isPlainObject(block) && block.type === "text" && typeof block.text === "string")
    .map((block) => block.text as string);
  return texts.length > 0 ? texts.join("\n") : null;
}

function errorResult(text: string, details?: Record<string, unknown>) {
  return {
    isError: true,
    content: [{ type: "text", text }],
    ...(details ? { details } : {}),
  };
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
      async execute(_toolCallId, params, signal, onUpdate, ctx) {
        const subagentType = typeof params.subagent_type === "string" ? params.subagent_type : "";
        if (!subagentType || !SUBAGENT_TYPE_RE.test(subagentType) || subagentType.includes("..")) {
          return errorResult(`Invalid subagent_type: ${String(params.subagent_type)}`);
        }

        const prompt = typeof params.prompt === "string" ? params.prompt : "";
        if (!prompt) {
          return errorResult("prompt must be a non-empty string");
        }

        let resumeSessionId: string | undefined;
        if (params.resume_session_id !== undefined) {
          if (typeof params.resume_session_id !== "string" || !RESUME_SESSION_ID_RE.test(params.resume_session_id)) {
            return errorResult(`Invalid resume_session_id: ${String(params.resume_session_id)}`);
          }
          resumeSessionId = params.resume_session_id;
        }

        const effectiveCwd =
          typeof params.cwd === "string" && params.cwd.trim().length > 0
            ? params.cwd.trim()
            : (ctx?.cwd ?? process.cwd());

        const { foundPath, probedPaths } = resolveExpertProfilePath(subagentType, effectiveCwd);
        if (!foundPath) {
          return errorResult(
            `Expert profile "${subagentType}" not found. Probed:\n${probedPaths.join("\n")}`,
          );
        }

        const expert = parseExpertProfile(fs.readFileSync(foundPath, "utf8"));
        const agentId = `pi-worker-${crypto.randomUUID()}`;
        const rootSessionId = ctx?.sessionManager?.getSessionId() ?? "";
        const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "pi-forge-subagent-"));
        let workerLifecycleStarted = false;

        try {
          let additionalContext = "";
          if (config?.hooks["worker-start"] && config.exe) {
            const startOut = runForgeHook(config.exe, "worker-start", {
              session_id: rootSessionId,
              cwd: effectiveCwd,
              agent_id: agentId,
              agent_type: subagentType,
            });
            const specific =
              startOut && isPlainObject(startOut.hookSpecificOutput) ? startOut.hookSpecificOutput : null;
            if (specific && typeof specific.additionalContext === "string") {
              additionalContext = specific.additionalContext;
            }
          }

          const sessionDir = resolveSessionDir();
          const args = ["--mode", "json", "-p", "--session-dir", sessionDir];
          if (resumeSessionId) {
            args.push("--session", resumeSessionId);
          }

          const subagentTools = buildSubagentTools(expert.tools);
          if (subagentTools.length > 0) {
            args.push("--tools", subagentTools.join(","));
          }

          const effectiveModel = resolveEffectiveModel(expert.model, ctx?.model);
          if (effectiveModel) {
            args.push("--model", effectiveModel);
          }

          const thinkingLevel = pi.getThinkingLevel?.();
          if (typeof thinkingLevel === "string" && thinkingLevel.trim().length > 0) {
            args.push("--thinking", thinkingLevel.trim());
          }

          if (expert.body.length > 0) {
            const expertPromptFile = path.join(tmpDir, "expert-prompt.md");
            fs.writeFileSync(expertPromptFile, expert.body, "utf8");
            args.push("--append-system-prompt", expertPromptFile);
          }

          if (additionalContext.length > 0) {
            const workerCoreFile = path.join(tmpDir, "worker-core.md");
            fs.writeFileSync(workerCoreFile, additionalContext, "utf8");
            args.push("--append-system-prompt", workerCoreFile);
          }

          if (Buffer.byteLength(prompt, "utf8") > PROMPT_FILE_THRESHOLD_BYTES) {
            const promptFile = path.join(tmpDir, "prompt.md");
            fs.writeFileSync(promptFile, prompt, "utf8");
            args.push(`@${promptFile}`);
          } else {
            args.push("--", prompt);
          }

          workerLifecycleStarted = true;
          const spawnResult = await new Promise<{
            exitCode: number | null;
            signal: NodeJS.Signals | null;
            stderrTail: string;
            sessionId: string | null;
            turns: number;
            lastTool: string | null;
            lastAssistantText: string | null;
            usage: {
              input: number;
              output: number;
              cacheRead: number;
              cacheWrite: number;
              totalTokens: number;
              cost: number;
            };
            spawnError?: string;
          }>((resolve) => {
            // Windows 无 pi.exe，sh 启动脚本与 .cmd 垫片都不能被不带 shell 的 spawn 执行，故复用当前 pi 进程入口（node + cli.js，同 pi-launcher.js）
            const [command, commandArgs] =
              process.platform === "win32" ? [process.execPath, [process.argv[1], ...args]] : ["pi", args];
            const child = spawn(command, commandArgs, {
              cwd: effectiveCwd,
              env: {
                ...process.env,
                FORGE_AGENT_ID: agentId,
                FORGE_AGENT_TYPE: subagentType,
                FORGE_ROOT_SESSION_ID: rootSessionId,
              },
              stdio: ["ignore", "pipe", "pipe"],
              windowsHide: true,
            });

            let stdoutBuf = "";
            let stderrTail = "";
            let sessionId: string | null = null;
            let turns = 0;
            let lastTool: string | null = null;
            let lastAssistantText: string | null = null;
            const usage = {
              input: 0,
              output: 0,
              cacheRead: 0,
              cacheWrite: 0,
              totalTokens: 0,
              cost: 0,
            };
            let settled = false;
            let killTimer: ReturnType<typeof setTimeout> | undefined;

            const emitProgress = () => {
              if (!onUpdate) {
                return;
              }
              const toolPart = lastTool ? ` tool=${lastTool}` : "";
              onUpdate({
                content: [
                  {
                    type: "text",
                    text: `[${subagentType}] turn=${turns}${toolPart} tokens=${usage.totalTokens} cost=$${usage.cost.toFixed(4)}`,
                  },
                ],
                details: {
                  agentId,
                  subagentType,
                  sessionId,
                  turns,
                  lastTool,
                  usage: { ...usage },
                },
              });
            };

            const handleNdjsonLine = (line: string) => {
              const trimmed = line.trim();
              if (!trimmed) {
                return;
              }
              let event: unknown;
              try {
                event = JSON.parse(trimmed);
              } catch {
                return;
              }
              if (!isPlainObject(event)) {
                return;
              }

              if (event.type === "session") {
                if (typeof event.session_id === "string" && event.session_id) {
                  sessionId = event.session_id;
                } else if (typeof event.id === "string" && event.id) {
                  sessionId = event.id;
                }
              } else if (event.type === "turn_start") {
                turns += 1;
                emitProgress();
              } else if (event.type === "tool_execution_start") {
                if (typeof event.toolName === "string") {
                  lastTool = event.toolName;
                } else if (typeof event.tool_name === "string") {
                  lastTool = event.tool_name;
                }
                emitProgress();
              } else if (event.type === "message_end") {
                const text = extractAssistantText(event.message);
                if (text !== null) {
                  lastAssistantText = text;
                }
                const msgUsage = isPlainObject(event.message) && isPlainObject(event.message.usage)
                  ? event.message.usage
                  : null;
                if (msgUsage) {
                  if (typeof msgUsage.input === "number") usage.input += msgUsage.input;
                  if (typeof msgUsage.output === "number") usage.output += msgUsage.output;
                  if (typeof msgUsage.cacheRead === "number") usage.cacheRead += msgUsage.cacheRead;
                  if (typeof msgUsage.cacheWrite === "number") usage.cacheWrite += msgUsage.cacheWrite;
                  if (typeof msgUsage.totalTokens === "number") {
                    usage.totalTokens += msgUsage.totalTokens;
                  } else {
                    usage.totalTokens = usage.input + usage.output + usage.cacheRead + usage.cacheWrite;
                  }
                  if (isPlainObject(msgUsage.cost) && typeof msgUsage.cost.total === "number") {
                    usage.cost += msgUsage.cost.total;
                  } else if (typeof msgUsage.cost === "number") {
                    usage.cost += msgUsage.cost;
                  }
                }
                emitProgress();
              }
            };

            const onAbort = () => {
              if (settled) {
                return;
              }
              if (process.platform === "win32") {
                child.kill();
                return;
              }
              child.kill("SIGTERM");
              killTimer = setTimeout(() => {
                if (!settled) {
                  child.kill("SIGKILL");
                }
              }, 3000);
              killTimer.unref();
            };

            if (signal) {
              if (signal.aborted) {
                onAbort();
              } else {
                signal.addEventListener("abort", onAbort, { once: true });
              }
            }

            child.stdout?.on("data", (chunk: Buffer | string) => {
              stdoutBuf += chunk.toString();
              let nlIdx = stdoutBuf.indexOf("\n");
              while (nlIdx !== -1) {
                const line = stdoutBuf.slice(0, nlIdx);
                stdoutBuf = stdoutBuf.slice(nlIdx + 1);
                handleNdjsonLine(line);
                nlIdx = stdoutBuf.indexOf("\n");
              }
            });

            child.stderr?.on("data", (chunk: Buffer | string) => {
              stderrTail = appendStderrTail(stderrTail, chunk.toString());
            });

            child.on("error", (err) => {
              if (settled) {
                return;
              }
              settled = true;
              if (killTimer) clearTimeout(killTimer);
              signal?.removeEventListener("abort", onAbort);
              resolve({
                exitCode: null,
                signal: null,
                stderrTail: appendStderrTail(stderrTail, err.message),
                sessionId,
                turns,
                lastTool,
                lastAssistantText,
                usage,
                spawnError: err.message,
              });
            });

            child.on("close", (code, exitSignal) => {
              if (settled) {
                return;
              }
              settled = true;
              if (killTimer) clearTimeout(killTimer);
              signal?.removeEventListener("abort", onAbort);
              if (stdoutBuf.trim()) {
                handleNdjsonLine(stdoutBuf);
              }
              resolve({
                exitCode: code,
                signal: exitSignal,
                stderrTail,
                sessionId,
                turns,
                lastTool,
                lastAssistantText,
                usage,
              });
            });
          });

          if (spawnResult.exitCode !== 0 || spawnResult.spawnError) {
            return errorResult(
              `forge_subagent failed (subagent_type=${subagentType}, agent_id=${agentId}, session_id=${spawnResult.sessionId ?? "none"}, exit_code=${String(spawnResult.exitCode)}, signal=${String(spawnResult.signal)})\n--- stderr tail ---\n${spawnResult.stderrTail}`,
              {
                ok: false,
                exitCode: spawnResult.exitCode,
                signal: spawnResult.signal,
                agentId,
                subagentType,
                session_id: spawnResult.sessionId,
                stderrTail: spawnResult.stderrTail,
                turns: spawnResult.turns,
                lastTool: spawnResult.lastTool,
                usage: spawnResult.usage,
              },
            );
          }

          const bodyText = spawnResult.lastAssistantText ?? "";
          const suffix = spawnResult.sessionId ? `\n\n[forge_subagent session_id=${spawnResult.sessionId}]` : "";
          return {
            content: [{ type: "text", text: `${bodyText}${suffix}`.trim() }],
            details: {
              ok: true,
              exitCode: 0,
              agentId,
              subagentType,
              session_id: spawnResult.sessionId,
              turns: spawnResult.turns,
              lastTool: spawnResult.lastTool,
              usage: spawnResult.usage,
            },
          };
        } finally {
          try {
            if (workerLifecycleStarted && config?.hooks["worker-stop"] && config.exe) {
              runForgeHook(config.exe, "worker-stop", {
                session_id: rootSessionId,
                cwd: effectiveCwd,
                agent_id: agentId,
                agent_type: subagentType,
              });
            }
          } finally {
            fs.rmSync(tmpDir, { recursive: true, force: true });
          }
        }
      },
    });
  }
}
