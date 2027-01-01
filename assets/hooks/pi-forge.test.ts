import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import * as childProcess from "node:child_process";
import { EventEmitter } from "node:events";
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

interface FakePiInvocation {
  argv: string[];
  cwd: string;
  env: {
    FORGE_AGENT_ID?: string;
    FORGE_AGENT_TYPE?: string;
    FORGE_ROOT_SESSION_ID?: string;
  };
  appendSystemPrompts: Array<{ path: string; content: string }>;
  promptFile: { path: string; content: string } | null;
}

function createFakePi(dir: string): {
  binDir: string;
  readInvocations: () => FakePiInvocation[];
} {
  const binDir = path.join(dir, "fake-pi-bin");
  fs.mkdirSync(binDir, { recursive: true });
  const invocationsPath = path.join(dir, "pi-invocations.jsonl");
  const scriptPath = path.join(binDir, "pi");

  const source = `#!/usr/bin/env bun
import * as fs from "node:fs";

const invocationsPath = ${JSON.stringify(invocationsPath)};
const argv = process.argv.slice(2);
const appendSystemPrompts = [];
let promptFile = null;

for (let i = 0; i < argv.length; i += 1) {
  if (argv[i] === "--append-system-prompt" && i + 1 < argv.length) {
    const filePath = argv[i + 1];
    appendSystemPrompts.push({
      path: filePath,
      content: fs.existsSync(filePath) ? fs.readFileSync(filePath, "utf8") : "",
    });
    i += 1;
  } else if (argv[i].startsWith("@")) {
    const filePath = argv[i].slice(1);
    promptFile = {
      path: filePath,
      content: fs.existsSync(filePath) ? fs.readFileSync(filePath, "utf8") : "",
    };
  }
}

fs.appendFileSync(
  invocationsPath,
  JSON.stringify({
    argv,
    cwd: process.cwd(),
    env: {
      FORGE_AGENT_ID: process.env.FORGE_AGENT_ID,
      FORGE_AGENT_TYPE: process.env.FORGE_AGENT_TYPE,
      FORGE_ROOT_SESSION_ID: process.env.FORGE_ROOT_SESSION_ID,
    },
    appendSystemPrompts,
    promptFile,
  }) + "\\n",
);

const mode = process.env.FAKE_PI_MODE || "normal";
if (mode === "multi-turn-stream") {
  process.stdout.write(JSON.stringify({ type: "session", id: "pi-worker-stream-1" }) + "\\n");
  process.stdout.write(JSON.stringify({ type: "turn_start" }) + "\\n");
  process.stdout.write(JSON.stringify({ type: "tool_execution_start", toolName: "read" }) + "\\n");
  process.stdout.write(
    JSON.stringify({
      type: "message_end",
      message: {
        role: "assistant",
        content: [{ type: "text", text: "step 1" }],
        usage: { input: 100, output: 25, cacheRead: 10, cacheWrite: 0, totalTokens: 135, cost: { total: 0.0015 } },
      },
    }) + "\\n",
  );
  setTimeout(() => {
    process.stdout.write(JSON.stringify({ type: "turn_start" }) + "\\n");
    process.stdout.write(JSON.stringify({ type: "tool_execution_start", toolName: "edit" }) + "\\n");
    process.stdout.write(
      JSON.stringify({
        type: "message_end",
        message: {
          role: "assistant",
          content: [{ type: "text", text: "final streamed answer" }],
          usage: { input: 200, output: 50, cacheRead: 20, cacheWrite: 5, totalTokens: 275, cost: { total: 0.0035 } },
        },
      }) + "\\n",
    );
    process.exit(0);
  }, 30);
} else if (mode === "nonzero-exit") {
  process.stdout.write(JSON.stringify({ type: "session", id: "pi-worker-fail-1" }) + "\\n");
  process.stdout.write(JSON.stringify({ type: "tool_execution_start", toolName: "bash" }) + "\\n");
  for (let i = 1; i <= 59; i += 1) {
    process.stderr.write(\`stderr line \${i}: diagnostic noise\\n\`);
  }
  process.stderr.write("stderr line 60: STDERR_TAIL_SENTINEL\\n");
  process.exit(42);
} else if (mode === "ignore-sigterm") {
  process.on("SIGTERM", () => {});
  process.stdout.write(JSON.stringify({ type: "session", id: "pi-worker-abort-1" }) + "\\n");
  if (process.env.FAKE_PI_READY_FILE) {
    fs.writeFileSync(process.env.FAKE_PI_READY_FILE, "ready", "utf8");
  }
  setInterval(() => {}, 1000);
} else {
  process.stdout.write(JSON.stringify({ type: "session", id: "pi-worker-session-1" }) + "\\n");
  process.stdout.write(JSON.stringify({ type: "turn_start" }) + "\\n");
  process.stdout.write(
    JSON.stringify({
      type: "message_end",
      message: { role: "assistant", content: [{ type: "text", text: "worker done" }] },
    }) + "\\n",
  );
}
`;

  fs.writeFileSync(scriptPath, source, "utf8");
  fs.chmodSync(scriptPath, 0o755);

  if (process.platform === "win32") {
    // hook 在 Windows 复用当前进程入口（execPath + argv[1]）而非 PATH 查找，把入口指向 fake pi
    process.argv[1] = scriptPath;
  }

  return {
    binDir,
    readInvocations(): FakePiInvocation[] {
      if (!fs.existsSync(invocationsPath)) {
        return [];
      }
      return fs
        .readFileSync(invocationsPath, "utf8")
        .split("\n")
        .filter((line) => line.trim().length > 0)
        .map((line) => JSON.parse(line) as FakePiInvocation);
    },
  };
}

const WORKER_ARGS = [
  "--mode",
  "json",
  "-p",
  "--session-dir",
  expect.any(String),
  "--tools",
  "read",
  "--thinking",
  "medium",
  "--",
  "do work",
];

async function recordForgeSubagentSpawn(
  tempDir: string,
  platform: string,
): Promise<{ file: unknown; args: unknown[] }> {
  const projectDir = path.join(tempDir, "project");
  process.env.PI_CODING_AGENT_DIR = path.join(tempDir, "pi-coding-dir");
  writeExpertFile(path.join(projectDir, ".pi"), "builder", "---\ntools: read\n---\n");

  const register = await loadExtensionWithConfig(tempDir, {
    exe: "",
    hooks: {
      "pre-tool-use": false,
      "worker-start": false,
      "worker-stop": false,
      stop: false,
    },
  });
  const mockPi = createMockPiApi();
  register(mockPi.api);
  const tool = mockPi.getTool("forge_subagent")!;

  const platformDescriptor = Object.getOwnPropertyDescriptor(process, "platform")!;
  Object.defineProperty(process, "platform", { value: platform, configurable: true, writable: true });
  const spawnSpy = spyOn(childProcess, "spawn").mockImplementation((() => {
    const child = Object.assign(new EventEmitter(), { kill: () => true });
    process.nextTick(() => child.emit("close", 0, null));
    return child;
  }) as unknown as typeof childProcess.spawn);
  try {
    await tool.execute("tc-spawn", { subagent_type: "builder", prompt: "do work" }, undefined, undefined, makeCtx("sid-spawn", projectDir));
    expect(spawnSpy).toHaveBeenCalledTimes(1);
    const [file, args] = spawnSpy.mock.calls[0];
    return { file, args };
  } finally {
    spawnSpy.mockRestore();
    Object.defineProperty(process, "platform", platformDescriptor);
  }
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

function makeCtx(sessionId: string, cwd = "/repo/demo", model?: { provider?: string; id?: string } | string) {
  return {
    cwd,
    model,
    sessionManager: {
      getSessionId: () => sessionId,
    },
  };
}

function writeExpertFile(baseDir: string, name: string, content: string): string {
  const agentsDir = path.join(baseDir, "agents");
  fs.mkdirSync(agentsDir, { recursive: true });
  const filePath = path.join(agentsDir, `${name}.md`);
  fs.writeFileSync(filePath, content, "utf8");
  return filePath;
}

describe("pi-forge extension", () => {
  let tempDir: string;
  let savedEnv: Record<string, string | undefined>;
  let savedArgv1: string | undefined;

  beforeEach(() => {
    tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "pi-forge-test-"));
    savedArgv1 = process.argv[1];
    savedEnv = {
      FORGE_AGENT_ID: process.env.FORGE_AGENT_ID,
      FORGE_AGENT_TYPE: process.env.FORGE_AGENT_TYPE,
      FORGE_ROOT_SESSION_ID: process.env.FORGE_ROOT_SESSION_ID,
      FAKE_PI_MODE: process.env.FAKE_PI_MODE,
      FAKE_PI_READY_FILE: process.env.FAKE_PI_READY_FILE,
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      USERPROFILE: process.env.USERPROFILE,
      PI_CODING_AGENT_DIR: process.env.PI_CODING_AGENT_DIR,
    };
    delete process.env.FORGE_AGENT_ID;
    delete process.env.FORGE_AGENT_TYPE;
    delete process.env.FORGE_ROOT_SESSION_ID;
    delete process.env.PI_CODING_AGENT_DIR;
    delete process.env.FAKE_PI_MODE;
    delete process.env.FAKE_PI_READY_FILE;
  });

  afterEach(() => {
    for (const [k, v] of Object.entries(savedEnv)) {
      if (v === undefined) {
        delete process.env[k];
      } else {
        process.env[k] = v;
      }
    }
    process.argv[1] = savedArgv1;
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

  test("forge_subagent resolves expert (Project > PI_CODING_AGENT_DIR > ~/.pi/agent), strips frontmatter, and injects two --append-system-prompt files", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({
      "worker-start": {
        hookSpecificOutput: {
          hookEventName: "SubagentStart",
          additionalContext: "## Worker Core\nFollow TDD strictly.",
        },
      },
    });
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    const piCodingDir = path.join(tempDir, "pi-coding-dir");
    const homeDir = path.join(tempDir, "home");
    process.env.PI_CODING_AGENT_DIR = piCodingDir;
    process.env.HOME = homeDir;
    process.env.USERPROFILE = homeDir;

    const projectExpert = writeExpertFile(
      path.join(projectDir, ".pi"),
      "feature-builder",
      "---\ntools: read, grep\n---\nProject Expert Body",
    );
    const envUserExpert = writeExpertFile(
      piCodingDir,
      "feature-builder",
      "---\ntools: read\n---\nEnv User Expert Body",
    );
    writeExpertFile(
      path.join(homeDir, ".pi", "agent"),
      "feature-builder",
      "---\ntools: read\n---\nHome User Expert Body",
    );

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;

    await tool.execute("tc-1", { subagent_type: "feature-builder", prompt: "do work" }, undefined, undefined, makeCtx("sid-1", projectDir));
    fs.rmSync(projectExpert);
    await tool.execute("tc-2", { subagent_type: "feature-builder", prompt: "do work" }, undefined, undefined, makeCtx("sid-1", projectDir));
    fs.rmSync(envUserExpert);
    await tool.execute("tc-3", { subagent_type: "feature-builder", prompt: "do work" }, undefined, undefined, makeCtx("sid-1", projectDir));

    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(3);
    expect(invocations[0].appendSystemPrompts.map((p) => p.content)).toEqual([
      "Project Expert Body",
      "## Worker Core\nFollow TDD strictly.",
    ]);
    expect(invocations[1].appendSystemPrompts.map((p) => p.content)).toEqual([
      "Env User Expert Body",
      "## Worker Core\nFollow TDD strictly.",
    ]);
    expect(invocations[2].appendSystemPrompts.map((p) => p.content)).toEqual([
      "Home User Expert Body",
      "## Worker Core\nFollow TDD strictly.",
    ]);

    for (const inv of invocations) {
      for (const promptFile of inv.appendSystemPrompts) {
        expect(fs.existsSync(promptFile.path)).toBe(false);
      }
    }
  });

  test("forge_subagent skips worker-start when disabled and errors when expert profile is missing", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({
      "worker-start": {
        hookSpecificOutput: {
          hookEventName: "SubagentStart",
          additionalContext: "should not be injected",
        },
      },
    });
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    const homeDir = path.join(tempDir, "home");
    process.env.HOME = homeDir;
    process.env.USERPROFILE = homeDir;
    writeExpertFile(path.join(projectDir, ".pi"), "reviewer", "---\ntools: read\n---\nReviewer Body");

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": false,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;

    await tool.execute("tc-1", { subagent_type: "reviewer", prompt: "review" }, undefined, undefined, makeCtx("sid-2", projectDir));
    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(1);
    expect(invocations[0].appendSystemPrompts.map((p) => p.content)).toEqual(["Reviewer Body"]);
    expect(fakeForge.readCalls()).toHaveLength(0);

    const missingRes = (await tool.execute(
      "tc-2",
      { subagent_type: "nonexistent", prompt: "review" },
      undefined,
      undefined,
      makeCtx("sid-2", projectDir),
    )) as { isError?: boolean; content: Array<{ text: string }> };
    expect(missingRes.isError).toBe(true);
    expect(missingRes.content[0].text).toContain("nonexistent");
    expect(fakePi.readInvocations()).toHaveLength(1);
  });

  test("forge_subagent filters --tools to Pi builtins plus mcp__forge__* when configured, and inherits main --model and --thinking", async () => {
    const fakeForge = createFakeForge(tempDir);
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    writeExpertFile(
      path.join(projectDir, ".pi"),
      "mixed-tools",
      "---\ntools: read, grep, mcp__forge__submit_task, unknown_tool, edit, read\n---\nMixed Body",
    );
    writeExpertFile(
      path.join(projectDir, ".pi"),
      "pinned-model",
      "---\ntools: bash, ls\nmodel: openai/gpt-5\n---\nPinned Body",
    );

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": false,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;
    const ctx = makeCtx("sid-3", projectDir, { provider: "anthropic", id: "claude-sonnet-4" });

    await tool.execute("tc-1", { subagent_type: "mixed-tools", prompt: "go" }, undefined, undefined, ctx);
    await tool.execute("tc-2", { subagent_type: "pinned-model", prompt: "go" }, undefined, undefined, ctx);

    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(2);

    const argv0 = invocations[0].argv;
    expect(argv0).toContain("--tools");
    expect(argv0[argv0.indexOf("--tools") + 1]).toBe("read,grep,edit,mcp__forge__*");
    expect(argv0[argv0.indexOf("--model") + 1]).toBe("anthropic/claude-sonnet-4");
    expect(argv0[argv0.indexOf("--thinking") + 1]).toBe("medium");

    const argv1 = invocations[1].argv;
    expect(argv1[argv1.indexOf("--tools") + 1]).toBe("bash,ls");
    expect(argv1[argv1.indexOf("--tools") + 1]).not.toContain("mcp__");
    expect(argv1[argv1.indexOf("--model") + 1]).toBe("openai/gpt-5");
    expect(argv1[argv1.indexOf("--thinking") + 1]).toBe("medium");
  });

  test("forge_subagent writes prompts > 16KB to @<tmpFile>, keeps <= 16KB inline, and honors cwd", async () => {
    const fakeForge = createFakeForge(tempDir);
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    const customCwd = path.join(tempDir, "custom-workdir");
    const piCodingDir = path.join(tempDir, "pi-coding-dir");
    fs.mkdirSync(projectDir, { recursive: true });
    fs.mkdirSync(customCwd, { recursive: true });
    process.env.PI_CODING_AGENT_DIR = piCodingDir;
    writeExpertFile(piCodingDir, "builder", "---\ntools: read\n---\nBuilder");

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": false,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;

    const inlinePrompt = "x".repeat(16_384);
    const largePrompt = "y".repeat(16_385);

    await tool.execute(
      "tc-1",
      { subagent_type: "builder", prompt: inlinePrompt },
      undefined,
      undefined,
      makeCtx("sid-4", projectDir),
    );
    await tool.execute(
      "tc-2",
      { subagent_type: "builder", prompt: largePrompt, cwd: customCwd },
      undefined,
      undefined,
      makeCtx("sid-4", projectDir),
    );

    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(2);

    expect(invocations[0].promptFile).toBeNull();
    expect(invocations[0].argv.slice(-2)).toEqual(["--", inlinePrompt]);
    expect(fs.realpathSync(invocations[0].cwd)).toBe(fs.realpathSync(projectDir));

    expect(invocations[1].promptFile).not.toBeNull();
    expect(invocations[1].promptFile?.content).toBe(largePrompt);
    expect(invocations[1].argv.at(-1)).toBe(`@${invocations[1].promptFile?.path}`);
    expect(fs.existsSync(invocations[1].promptFile!.path)).toBe(false);
    expect(fs.realpathSync(invocations[1].cwd)).toBe(fs.realpathSync(customCwd));
  });

  test("forge_subagent passes FORGE_AGENT_ID, FORGE_AGENT_TYPE, and FORGE_ROOT_SESSION_ID to subprocess", async () => {
    const fakeForge = createFakeForge(tempDir);
    fakeForge.setResponses({});
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    writeExpertFile(path.join(projectDir, ".pi"), "feature-builder", "---\ntools: read\n---\nBuilder");

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;

    await tool.execute(
      "tc-1",
      { subagent_type: "feature-builder", prompt: "run" },
      undefined,
      undefined,
      makeCtx("root-session-xyz", projectDir),
    );

    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(1);
    const env = invocations[0].env;
    expect(env.FORGE_AGENT_ID).toMatch(/^pi-worker-/);
    expect(env.FORGE_AGENT_TYPE).toBe("feature-builder");
    expect(env.FORGE_ROOT_SESSION_ID).toBe("root-session-xyz");

    const forgeCalls = fakeForge.readCalls();
    expect(forgeCalls).toHaveLength(1);
    expect(forgeCalls[0].argv).toEqual(["hook", "worker-start", "--agent", "pi"]);
    expect(forgeCalls[0].stdinJson.agent_id).toBe(env.FORGE_AGENT_ID);
    expect(forgeCalls[0].stdinJson.agent_type).toBe("feature-builder");
    expect(forgeCalls[0].stdinJson.session_id).toBe("root-session-xyz");
  });

  test("forge_subagent parses --mode json multi-turn stream and emits structured onUpdate progress", async () => {
    const fakeForge = createFakeForge(tempDir);
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;
    process.env.FAKE_PI_MODE = "multi-turn-stream";

    const projectDir = path.join(tempDir, "project");
    writeExpertFile(path.join(projectDir, ".pi"), "feature-builder", "---\ntools: read, edit\n---\nBuilder");

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": false,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;

    const updates: Array<{
      content: Array<{ text: string }>;
      details: {
        turns: number;
        lastTool: string | null;
        sessionId: string | null;
        usage: { totalTokens: number; cost: number };
      };
    }> = [];

    const res = (await tool.execute(
      "tc-stream",
      { subagent_type: "feature-builder", prompt: "stream work" },
      undefined,
      (u: unknown) => updates.push(u as (typeof updates)[number]),
      makeCtx("root-sid-stream", projectDir),
    )) as {
      content: Array<{ text: string }>;
      details: {
        ok: boolean;
        session_id: string;
        turns: number;
        lastTool: string;
        usage: { input: number; output: number; cacheRead: number; cacheWrite: number; totalTokens: number; cost: number };
      };
    };

    expect(updates.length).toBeGreaterThanOrEqual(6);
    expect(updates[0].details.turns).toBe(1);
    expect(updates[0].details.lastTool).toBeNull();
    expect(updates[1].details.lastTool).toBe("read");
    expect(updates[2].details.usage.totalTokens).toBe(135);
    expect(updates[2].details.usage.cost).toBeCloseTo(0.0015, 6);

    const lastUpdate = updates.at(-1)!;
    expect(lastUpdate.details.turns).toBe(2);
    expect(lastUpdate.details.lastTool).toBe("edit");
    expect(lastUpdate.details.usage.totalTokens).toBe(410);
    expect(lastUpdate.details.usage.cost).toBeCloseTo(0.005, 6);
    expect(lastUpdate.content[0].text).toContain("turn=2");
    expect(lastUpdate.content[0].text).toContain("tool=edit");
    expect(lastUpdate.content[0].text).toContain("tokens=410");

    expect(res.details.ok).toBe(true);
    expect(res.details.session_id).toBe("pi-worker-stream-1");
    expect(res.details.turns).toBe(2);
    expect(res.details.lastTool).toBe("edit");
    expect(res.details.usage).toEqual({
      input: 300,
      output: 75,
      cacheRead: 30,
      cacheWrite: 5,
      totalTokens: 410,
      cost: expect.closeTo(0.005, 6),
    });
    expect(res.content[0].text).toContain("final streamed answer");
    expect(res.content[0].text).toContain("[forge_subagent session_id=pi-worker-stream-1]");
  });

  test("forge_subagent sets --session-dir, passes validated resume_session_id, and rejects path traversal", async () => {
    const fakeForge = createFakeForge(tempDir);
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    const homeDir = path.join(tempDir, "home");
    const piCodingDir = path.join(tempDir, "pi-coding-dir");
    process.env.HOME = homeDir;
    process.env.USERPROFILE = homeDir;
    writeExpertFile(path.join(projectDir, ".pi"), "builder", "---\ntools: read\n---\nBuilder");

    const register = await loadExtensionWithConfig(tempDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": false,
        "worker-stop": false,
        stop: true,
      },
    });
    const mockPi = createMockPiApi();
    register(mockPi.api);
    const tool = mockPi.getTool("forge_subagent")!;

    const firstRes = (await tool.execute(
      "tc-1",
      { subagent_type: "builder", prompt: "first" },
      undefined,
      undefined,
      makeCtx("sid-sess", projectDir),
    )) as { details: { session_id: string } };
    expect(firstRes.details.session_id).toBe("pi-worker-session-1");

    process.env.PI_CODING_AGENT_DIR = piCodingDir;
    await tool.execute(
      "tc-2",
      { subagent_type: "builder", prompt: "second", resume_session_id: "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac" },
      undefined,
      undefined,
      makeCtx("sid-sess", projectDir),
    );

    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(2);
    expect(invocations[0].argv[invocations[0].argv.indexOf("--session-dir") + 1]).toBe(
      path.join(homeDir, ".pi", "agent", "sessions", "forge-subagents"),
    );
    expect(invocations[0].argv).not.toContain("--session");

    expect(invocations[1].argv[invocations[1].argv.indexOf("--session-dir") + 1]).toBe(
      path.join(piCodingDir, "sessions", "forge-subagents"),
    );
    expect(invocations[1].argv[invocations[1].argv.indexOf("--session") + 1]).toBe(
      "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac",
    );

    for (const badId of ["../escape", "dir/id", "id;rm", "has space", ""]) {
      const badRes = (await tool.execute(
        "tc-bad",
        { subagent_type: "builder", prompt: "bad", resume_session_id: badId },
        undefined,
        undefined,
        makeCtx("sid-sess", projectDir),
      )) as { isError?: boolean; content: Array<{ text: string }> };
      expect(badRes.isError).toBe(true);
      expect(badRes.content[0].text).toContain("Invalid resume_session_id");
    }
    expect(fakePi.readInvocations()).toHaveLength(2);
  });

  test("forge_subagent calls worker-stop on normal/nonzero-exit and returns structured stderr tail diagnosis", async () => {
    const fakeForge = createFakeForge(tempDir);
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;

    const projectDir = path.join(tempDir, "project");
    writeExpertFile(path.join(projectDir, ".pi"), "builder", "---\ntools: read\n---\nBuilder");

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
    const tool = mockPi.getTool("forge_subagent")!;

    const okRes = (await tool.execute(
      "tc-ok",
      { subagent_type: "builder", prompt: "ok" },
      undefined,
      undefined,
      makeCtx("sid-exit", projectDir),
    )) as { details: { ok: boolean; agentId: string } };
    expect(okRes.details.ok).toBe(true);

    process.env.FAKE_PI_MODE = "nonzero-exit";
    const failRes = (await tool.execute(
      "tc-fail",
      { subagent_type: "builder", prompt: "y".repeat(16_385) },
      undefined,
      undefined,
      makeCtx("sid-exit", projectDir),
    )) as {
      isError?: boolean;
      content: Array<{ text: string }>;
      details: { ok: boolean; exitCode: number; stderrTail: string; agentId: string; session_id: string };
    };

    expect(failRes.isError).toBe(true);
    expect(failRes.details.ok).toBe(false);
    expect(failRes.details.exitCode).toBe(42);
    expect(failRes.details.session_id).toBe("pi-worker-fail-1");
    expect(failRes.details.stderrTail).toContain("STDERR_TAIL_SENTINEL");
    expect(failRes.content[0].text).toContain("exit_code=42");
    expect(failRes.content[0].text).toContain("STDERR_TAIL_SENTINEL");

    const calls = fakeForge.readCalls();
    expect(calls.map((c) => c.argv[1])).toEqual(["worker-start", "worker-stop", "worker-start", "worker-stop"]);
    expect(calls[1].stdinJson.agent_id).toBe(calls[0].stdinJson.agent_id);
    expect(calls[3].stdinJson.agent_id).toBe(calls[2].stdinJson.agent_id);

    for (const inv of fakePi.readInvocations()) {
      for (const p of inv.appendSystemPrompts) {
        expect(fs.existsSync(p.path)).toBe(false);
      }
      if (inv.promptFile) {
        expect(fs.existsSync(inv.promptFile.path)).toBe(false);
      }
    }
  });

  test("forge_subagent escalates SIGTERM to SIGKILL on abort, calls worker-stop, and cleans temp files", async () => {
    const fakeForge = createFakeForge(tempDir);
    const fakePi = createFakePi(tempDir);
    process.env.PATH = `${fakePi.binDir}${path.delimiter}${savedEnv.PATH ?? ""}`;
    process.env.FAKE_PI_MODE = "ignore-sigterm";
    const readyFile = path.join(tempDir, "pi-ready.flag");
    process.env.FAKE_PI_READY_FILE = readyFile;

    const projectDir = path.join(tempDir, "project");
    writeExpertFile(path.join(projectDir, ".pi"), "builder", "---\ntools: read\n---\nBuilder");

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
    const tool = mockPi.getTool("forge_subagent")!;

    const abortController = new AbortController();
    const execPromise = tool.execute(
      "tc-abort",
      { subagent_type: "builder", prompt: "z".repeat(16_385) },
      abortController.signal,
      undefined,
      makeCtx("sid-abort", projectDir),
    ) as Promise<{
      isError?: boolean;
      details: { ok: boolean; signal: string | null; agentId: string };
    }>;

    const deadline = Date.now() + 4000;
    while (!fs.existsSync(readyFile) && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 20));
    }
    expect(fs.existsSync(readyFile)).toBe(true);
    abortController.abort();

    const abortRes = await execPromise;
    expect(abortRes.isError).toBe(true);
    expect(abortRes.details.ok).toBe(false);
    if (process.platform !== "win32") {
      expect(abortRes.details.signal).toBe("SIGKILL");
    }

    const calls = fakeForge.readCalls();
    expect(calls.map((c) => c.argv[1])).toEqual(["worker-start", "worker-stop"]);
    expect(calls[1].stdinJson.agent_id).toBe(calls[0].stdinJson.agent_id);

    const invocations = fakePi.readInvocations();
    expect(invocations).toHaveLength(1);
    for (const p of invocations[0].appendSystemPrompts) {
      expect(fs.existsSync(p.path)).toBe(false);
    }
    if (invocations[0].promptFile) {
      expect(fs.existsSync(invocations[0].promptFile.path)).toBe(false);
    }
  }, 10_000);

  test("forge_subagent on Windows re-uses the current pi entry (process.execPath + process.argv[1]) instead of spawning \"pi\" from PATH", async () => {
    const call = await recordForgeSubagentSpawn(tempDir, "win32");
    expect(call.file).toBe(process.execPath);
    expect(call.args).toEqual([process.argv[1], ...WORKER_ARGS]);
  });

  test("forge_subagent on non-Windows spawns \"pi\" from PATH with the worker args unchanged", async () => {
    const call = await recordForgeSubagentSpawn(tempDir, "linux");
    expect(call.file).toBe("pi");
    expect(call.args).toEqual(WORKER_ARGS);
  });
});
