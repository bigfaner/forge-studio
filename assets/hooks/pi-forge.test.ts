import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

interface HookConfig {
  exe: string;
  hooks: {
    "pre-tool-use": boolean;
    "worker-start": boolean;
    "worker-stop": boolean;
    stop: boolean;
  };
}

interface RecordedTool {
  name: string;
  label: string;
  description: string;
  parameters: Record<string, unknown>;
  execute: (...args: unknown[]) => Promise<unknown>;
}

interface FakeCall {
  argv: string[];
  cwd: string;
  stdinJson: Record<string, unknown>;
}

type EventHandler = (event: Record<string, unknown>, ctx: Record<string, unknown>) => Promise<unknown> | unknown;

function createMockPiApi() {
  const handlers = new Map<string, EventHandler[]>();
  const tools = new Map<string, RecordedTool>();

  const api = {
    on(eventName: string, handler: EventHandler) {
      const list = handlers.get(eventName) ?? [];
      list.push(handler);
      handlers.set(eventName, list);
    },
    registerTool(tool: RecordedTool) {
      tools.set(tool.name, tool);
    },
    getThinkingLevel() {
      return "medium";
    },
  };

  return {
    api,
    async emit(eventName: string, event: Record<string, unknown>, ctx: Record<string, unknown>) {
      const list = handlers.get(eventName) ?? [];
      let lastResult: unknown = undefined;
      for (const handler of list) {
        const res = await handler(event, ctx);
        if (res !== undefined) {
          lastResult = res;
        }
      }
      return lastResult;
    },
    getTool(name: string) {
      return tools.get(name);
    },
    toolNames() {
      return Array.from(tools.keys());
    },
  };
}

function createFakeForge(dir: string): { exe: string; setResponses: (map: Record<string, unknown>) => void; readCalls: () => FakeCall[] } {
  const scriptStatePath = path.join(dir, "forge-responses.json");
  const callsPath = path.join(dir, "forge-calls.jsonl");
  const runnerPath = path.join(dir, "fake-forge.mjs");

  const runnerSource = `#!/usr/bin/env bun
import * as fs from "node:fs";

const statePath = ${JSON.stringify(scriptStatePath)};
const callsPath = ${JSON.stringify(callsPath)};
const stdinText = fs.readFileSync(0, "utf8");
let stdinJson = {};
try {
  stdinJson = stdinText.trim() ? JSON.parse(stdinText) : {};
} catch {
  stdinJson = { raw: stdinText };
}
const argv = process.argv.slice(2);
fs.appendFileSync(callsPath, JSON.stringify({ argv, cwd: process.cwd(), stdinJson }) + "\\n");

const entry = argv[0] === "hook" ? argv[1] : "";
const responses = fs.existsSync(statePath) ? JSON.parse(fs.readFileSync(statePath, "utf8")) : {};
const resp = responses[entry];
if (resp !== undefined && resp !== null) {
  process.stdout.write(typeof resp === "string" ? resp : JSON.stringify(resp));
}
`;

  fs.writeFileSync(runnerPath, runnerSource, "utf8");
  fs.chmodSync(runnerPath, 0o755);

  let exe = runnerPath;
  if (process.platform === "win32") {
    const cmdPath = path.join(dir, "fake-forge.cmd");
    fs.writeFileSync(cmdPath, `@echo off\r\nbun "${runnerPath}" %*\r\n`, "utf8");
    exe = cmdPath;
  }

  return {
    exe,
    setResponses(map: Record<string, unknown>) {
      fs.writeFileSync(scriptStatePath, JSON.stringify(map), "utf8");
    },
    readCalls(): FakeCall[] {
      if (!fs.existsSync(callsPath)) {
        return [];
      }
      return fs
        .readFileSync(callsPath, "utf8")
        .split("\n")
        .filter((line) => line.trim().length > 0)
        .map((line) => JSON.parse(line) as FakeCall);
    },
  };
}

async function loadExtensionWithConfig(tempDir: string, config: HookConfig): Promise<(pi: unknown) => void> {
  const templatePath = path.resolve(import.meta.dir, "pi-forge.ts");
  const raw = fs.readFileSync(templatePath, "utf8");
  const endMarker = "forge-studio:managed-hook:end */";
  const endIdx = raw.indexOf(endMarker);
  if (!raw.startsWith("/* forge-studio:managed-hook:begin") || endIdx === -1) {
    throw new Error("pi-forge.ts missing managed hook header");
  }
  const body = raw.slice(endIdx + endMarker.length);
  const rendered = `/* forge-studio:managed-hook:begin\n${JSON.stringify(config, null, 2)}\n${endMarker}${body}`;
  const outPath = path.join(tempDir, `forge-ext-${Date.now()}-${Math.random().toString(16).slice(2)}.ts`);
  fs.writeFileSync(outPath, rendered, "utf8");
  const mod = await import(`${outPath}?t=${Date.now()}`);
  return mod.default;
}

function makeCtx(sessionId: string, cwd = "/repo/demo") {
  return {
    cwd,
    sessionManager: {
      getSessionId: () => sessionId,
    },
  };
}

describe("pi-forge extension", () => {
  let tempDir: string;
  let savedEnv: Record<string, string | undefined>;

  beforeEach(() => {
    tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "pi-forge-test-"));
    savedEnv = {
      FORGE_AGENT_ID: process.env.FORGE_AGENT_ID,
      FORGE_AGENT_TYPE: process.env.FORGE_AGENT_TYPE,
      FORGE_ROOT_SESSION_ID: process.env.FORGE_ROOT_SESSION_ID,
    };
    delete process.env.FORGE_AGENT_ID;
    delete process.env.FORGE_AGENT_TYPE;
    delete process.env.FORGE_ROOT_SESSION_ID;
  });

  afterEach(() => {
    for (const [k, v] of Object.entries(savedEnv)) {
      if (v === undefined) {
        delete process.env[k];
      } else {
        process.env[k] = v;
      }
    }
    fs.rmSync(tempDir, { recursive: true, force: true });
  });

  test("tool_call intercepts mcp__forge__* and forge_subagent and mutates event.input in place", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          hookEventName: "PreToolUse",
          permissionDecision: "allow",
          updatedInput: {
            slug: "demo-spec",
            session_id: "pi:main-sid-1",
            cwd: "/repo/demo",
          },
        },
      },
    });

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });

    const mockPi = createMockPiApi();
    register(mockPi.api);

    const mcpInput: Record<string, unknown> = { slug: "demo-spec", obsolete: true };
    const mcpRes = await mockPi.emit(
      "tool_call",
      { toolName: "mcp__forge__query_spec", input: mcpInput },
      makeCtx("main-sid-1", "/repo/demo"),
    );
    expect(mcpRes).toBeUndefined();
    expect(mcpInput).toEqual({
      slug: "demo-spec",
      session_id: "pi:main-sid-1",
      cwd: "/repo/demo",
    });
    expect("obsolete" in mcpInput).toBe(false);

    const subagentInput: Record<string, unknown> = { subagent_type: "feature-builder", prompt: "forge:task:demo:1.1" };
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          hookEventName: "PreToolUse",
          permissionDecision: "allow",
          updatedInput: {
            subagent_type: "feature-builder",
            prompt: "expanded brief",
          },
        },
      },
    });
    await mockPi.emit(
      "tool_call",
      { toolName: "forge_subagent", input: subagentInput },
      makeCtx("main-sid-1", "/repo/demo"),
    );
    expect(subagentInput).toEqual({
      subagent_type: "feature-builder",
      prompt: "expanded brief",
    });

    await mockPi.emit("tool_call", { toolName: "read", input: { path: "a.ts" } }, makeCtx("main-sid-1"));

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(2);
    expect(calls[0].argv).toEqual(["hook", "pre-tool-use", "--agent", "pi"]);
    expect(calls[0].stdinJson).toEqual({
      session_id: "main-sid-1",
      cwd: "/repo/demo",
      tool_name: "mcp__forge__query_spec",
      tool_input: { slug: "demo-spec", obsolete: true },
    });
    expect(calls[1].argv).toEqual(["hook", "pre-tool-use", "--agent", "pi"]);
    expect(calls[1].stdinJson.tool_name).toBe("forge_subagent");
  });

  test("tool_call in worker subprocess forces FORGE_ROOT_SESSION_ID and attaches agent_id/agent_type", async () => {
    process.env.FORGE_AGENT_ID = "pi-worker-42";
    process.env.FORGE_AGENT_TYPE = "feature-builder";
    process.env.FORGE_ROOT_SESSION_ID = "root-sid-999";

    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({});

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });

    const mockPi = createMockPiApi();
    register(mockPi.api);

    await mockPi.emit(
      "tool_call",
      { toolName: "mcp__forge__submit_task", input: { slug: "demo", local_id: "1.1" } },
      makeCtx("worker-own-sid-should-not-be-used", "/repo/demo"),
    );

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(1);
    expect(calls[0].stdinJson).toEqual({
      session_id: "root-sid-999",
      cwd: "/repo/demo",
      agent_id: "pi-worker-42",
      agent_type: "feature-builder",
      tool_name: "mcp__forge__submit_task",
      tool_input: { slug: "demo", local_id: "1.1" },
    });
  });

  test("tool_call skips forge hook when pre-tool-use is disabled", async () => {
    const fakeForge = createFakeForge(tempDir);
    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": false,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });

    const mockPi = createMockPiApi();
    register(mockPi.api);

    await mockPi.emit(
      "tool_call",
      { toolName: "mcp__forge__query_spec", input: { slug: "demo" } },
      makeCtx("main-sid-1"),
    );
    expect(fakeForge.readCalls()).toHaveLength(0);
  });

  test("tool_call returns { block: true, reason } when pre-tool-use denies", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          hookEventName: "PreToolUse",
          permissionDecision: "deny",
          permissionDecisionReason: "code-reviewer cannot call submit_task",
        },
      },
    });

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });

    const mockPi = createMockPiApi();
    register(mockPi.api);

    const res = await mockPi.emit(
      "tool_call",
      { toolName: "mcp__forge__submit_task", input: { slug: "demo" } },
      makeCtx("main-sid-1"),
    );
    expect(res).toEqual({
      block: true,
      reason: "code-reviewer cannot call submit_task",
    });
  });

  test("agent_before_settle calls forge hook stop in non-worker session and blocks with custom_message", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({
      stop: {
        decision: "block",
        reason: "Next task 2.2 is pending",
      },
    });

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });

    const mockPi = createMockPiApi();
    register(mockPi.api);

    const existingEntry = { type: "message", role: "assistant" };
    const blockRes = await mockPi.emit(
      "agent_before_settle",
      { entries: [existingEntry] },
      makeCtx("main-sid-2", "/repo/demo"),
    );

    expect(blockRes).toEqual({
      entries: [
        existingEntry,
        {
          type: "custom_message",
          customType: "forge-stop-gate",
          content: "Next task 2.2 is pending",
          display: false,
        },
      ],
      continue: true,
    });

    fakeForge.setResponses({});
    const passRes = await mockPi.emit("agent_before_settle", { entries: [] }, makeCtx("main-sid-2", "/repo/demo"));
    expect(passRes).toBeUndefined();

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(2);
    expect(calls[0].argv).toEqual(["hook", "stop", "--agent", "pi"]);
    expect(calls[0].stdinJson).toEqual({ session_id: "main-sid-2", cwd: "/repo/demo" });
  });

  test("agent_before_settle does not invoke forge when worker or stop hook disabled", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({
      stop: { decision: "block", reason: "should not be reached" },
    });

    process.env.FORGE_AGENT_ID = "pi-worker-1";
    const workerRegister = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });
    const workerPi = createMockPiApi();
    workerRegister(workerPi.api);
    expect(await workerPi.emit("agent_before_settle", { entries: [] }, makeCtx("worker-sid"))).toBeUndefined();

    delete process.env.FORGE_AGENT_ID;
    const disabledRegister = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: false,
      },
    });
    const disabledPi = createMockPiApi();
    disabledRegister(disabledPi.api);
    expect(await disabledPi.emit("agent_before_settle", { entries: [] }, makeCtx("main-sid"))).toBeUndefined();

    expect(fakeForge.readCalls()).toHaveLength(0);
  });

  test("forge_subagent is registered only in non-worker sessions with required schema", async () => {
    const fakeForge = createFakeForge(tempDir);
    const config: HookConfig = {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    };

    const mainRegister = await loadExtensionWithConfig(tempDir, config);
    const mainPi = createMockPiApi();
    mainRegister(mainPi.api);

    expect(mainPi.toolNames()).toEqual(["forge_subagent"]);
    const tool = mainPi.getTool("forge_subagent");
    expect(tool).toBeDefined();
    expect(tool?.parameters).toEqual({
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
    });

    process.env.FORGE_AGENT_ID = "pi-worker-99";
    const workerRegister = await loadExtensionWithConfig(tempDir, config);
    const workerPi = createMockPiApi();
    workerRegister(workerPi.api);
    expect(workerPi.toolNames()).toEqual([]);
  });
});
