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

interface FakeCall {
  argv: string[];
  cwd: string;
  stdinJson: Record<string, unknown>;
}

interface SessionMeta {
  id: string;
  parentID?: string | null;
  agent?: string;
  location?: {
    directory?: string;
  };
}

interface ToolHookInput {
  tool: string;
  id: string;
  sessionID: string;
  input: Record<string, unknown>;
}

type ToolHookHandler = (input: ToolHookInput) => Promise<void> | void;

const TEMPLATE_PATH = path.resolve(import.meta.dir, "opencode-forge.ts");
const BEGIN_MARKER = "/* forge-studio:managed-hook:begin";
const END_MARKER = "forge-studio:managed-hook:end */";

function createFakeForge(dir: string): {
  exe: string;
  setResponses: (map: Record<string, unknown>) => void;
  readCalls: () => FakeCall[];
} {
  const statePath = path.join(dir, "forge-responses.json");
  const callsPath = path.join(dir, "forge-calls.jsonl");
  const runnerPath = path.join(dir, "fake-forge.mjs");

  const runnerSource = `#!/usr/bin/env bun
import * as fs from "node:fs";

const statePath = ${JSON.stringify(statePath)};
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
      fs.writeFileSync(statePath, JSON.stringify(map), "utf8");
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

function createMockOpenCodeCtx(sessions: Record<string, SessionMeta>) {
  const hookHandlers = new Map<string, ToolHookHandler[]>();
  const prompts: Array<{ sessionID: string; text: string }> = [];
  const eventQueue: Array<Record<string, unknown>> = [];
  let closed = false;
  let notify: (() => void) | null = null;

  const ctx = {
    tool: {
      hook(name: string, handler: ToolHookHandler) {
        const list = hookHandlers.get(name) ?? [];
        list.push(handler);
        hookHandlers.set(name, list);
      },
    },
    session: {
      async get(params: { sessionID: string }) {
        return sessions[params.sessionID] ?? null;
      },
      async prompt(params: { sessionID: string; text: string }) {
        prompts.push(params);
      },
    },
    event: {
      async *subscribe(_params: Record<string, unknown>) {
        while (!closed || eventQueue.length > 0) {
          if (eventQueue.length > 0) {
            yield eventQueue.shift()!;
            continue;
          }
          await new Promise<void>((resolve) => {
            notify = resolve;
          });
        }
      },
    },
  };

  return {
    ctx,
    prompts,
    async runBefore(input: ToolHookInput) {
      const list = hookHandlers.get("execute.before") ?? [];
      for (const handler of list) {
        await handler(input);
      }
    },
    async runAfter(input: ToolHookInput) {
      const list = hookHandlers.get("execute.after") ?? [];
      for (const handler of list) {
        await handler(input);
      }
    },
    pushEvent(ev: Record<string, unknown>) {
      eventQueue.push(ev);
      if (notify) {
        const wake = notify;
        notify = null;
        wake();
      }
    },
    closeEvents() {
      closed = true;
      if (notify) {
        const wake = notify;
        notify = null;
        wake();
      }
    },
  };
}

let loadSeq = 0;

async function loadPluginWithConfig(tmpDir: string, config: HookConfig) {
  const raw = fs.readFileSync(TEMPLATE_PATH, "utf8");
  const endIdx = raw.indexOf(END_MARKER);
  if (!raw.startsWith(BEGIN_MARKER) || endIdx === -1) {
    throw new Error("Invalid managed header in opencode-forge.ts");
  }
  const patched = `${BEGIN_MARKER}\n${JSON.stringify(config, null, 2)}\n${END_MARKER}${raw.slice(endIdx + END_MARKER.length)}`;
  loadSeq += 1;
  const pluginPath = path.join(tmpDir, `opencode-forge-${loadSeq}.ts`);
  fs.writeFileSync(pluginPath, patched, "utf8");
  const mod = (await import(`${pluginPath}?v=${loadSeq}`)) as {
    default: {
      id: string;
      setup: (ctx: unknown) => Promise<void>;
    };
  };
  return mod.default;
}

describe("opencode-forge plugin", () => {
  let tmpDir: string;

  beforeEach(() => {
    tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "opencode-forge-test-"));
  });

  afterEach(() => {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  });

  test("template has valid ManagedScript header and exports { id: 'forge', setup }", async () => {
    const raw = fs.readFileSync(TEMPLATE_PATH, "utf8");
    expect(raw.startsWith(BEGIN_MARKER)).toBe(true);
    const endIdx = raw.indexOf(END_MARKER);
    expect(endIdx).toBeGreaterThan(BEGIN_MARKER.length);
    const header = JSON.parse(raw.slice(BEGIN_MARKER.length, endIdx).trim()) as HookConfig;
    expect(header.exe).toBe("");
    expect(header.hooks).toEqual({
      "pre-tool-use": false,
      "worker-start": false,
      "worker-stop": false,
      stop: false,
    });

    const fakeForge = createFakeForge(tmpDir);
    const plugin = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });
    expect(plugin.id).toBe("forge");
    expect(typeof plugin.setup).toBe("function");
  });

  test("execute.before intercepts forge_* (including Codemode) and mutates input.input in place", async () => {
    const fakeForge = createFakeForge(tmpDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          permissionDecision: "allow",
          updatedInput: {
            slug: "demo",
            session_id: "opencode:ses_main_01",
            cwd: "/repo/project",
          },
        },
      },
    });

    const mock = createMockOpenCodeCtx({
      ses_main_01: {
        id: "ses_main_01",
        parentID: null,
        location: { directory: "/repo/project" },
      },
    });

    const plugin = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });
    await plugin.setup(mock.ctx);

    const toolInput: Record<string, unknown> = { slug: "demo", extra: 1 };
    await mock.runBefore({
      tool: "forge_claim_task",
      id: "call_forge_1",
      sessionID: "ses_main_01",
      input: toolInput,
    });
    mock.closeEvents();

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(1);
    expect(calls[0]?.argv).toEqual(["hook", "pre-tool-use", "--agent", "opencode"]);
    expect(calls[0]?.stdinJson).toEqual({
      session_id: "ses_main_01",
      cwd: "/repo/project",
      tool_name: "mcp__forge__claim_task",
      tool_input: { slug: "demo", extra: 1 },
    });
    expect(toolInput).toEqual({
      slug: "demo",
      extra: 1,
      session_id: "opencode:ses_main_01",
      cwd: "/repo/project",
    });
  });

  test("execute.before resolves child session parentID as session_id and attaches agent_id/agent_type", async () => {
    const fakeForge = createFakeForge(tmpDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          permissionDecision: "allow",
          updatedInput: {
            slug: "demo",
            local_id: "1.1",
            result: "success",
            session_id: "opencode:ses_main_01",
          },
        },
      },
    });

    const mock = createMockOpenCodeCtx({
      ses_child_02: {
        id: "ses_child_02",
        parentID: "ses_main_01",
        agent: "feature-builder",
        location: { directory: "/repo/project" },
      },
    });

    const plugin = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });
    await plugin.setup(mock.ctx);

    const toolInput: Record<string, unknown> = {
      slug: "demo",
      local_id: "1.1",
      result: "success",
    };
    await mock.runBefore({
      tool: "forge_submit_task",
      id: "call_child_1",
      sessionID: "ses_child_02",
      input: toolInput,
    });
    mock.closeEvents();

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(1);
    expect(calls[0]?.stdinJson).toEqual({
      session_id: "ses_main_01",
      cwd: "/repo/project",
      agent_id: "ses_child_02",
      agent_type: "feature-builder",
      tool_name: "mcp__forge__submit_task",
      tool_input: {
        slug: "demo",
        local_id: "1.1",
        result: "success",
      },
    });
    expect(toolInput.session_id).toBe("opencode:ses_main_01");
  });

  test("execute.before maps subagent agent->subagent_type, only writes back updatedInput.prompt without leaking subagent_type, and prepends worker-start additionalContext", async () => {
    const fakeForge = createFakeForge(tmpDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          permissionDecision: "allow",
          updatedInput: {
            subagent_type: "feature-builder",
            prompt: "EXPANDED_BRIEF",
          },
        },
      },
      "worker-start": {
        hookSpecificOutput: {
          additionalContext: "<WORKER_CORE>",
        },
      },
    });

    const mock = createMockOpenCodeCtx({
      ses_main_01: {
        id: "ses_main_01",
        parentID: null,
        location: { directory: "/repo/project" },
      },
    });

    const plugin = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });
    await plugin.setup(mock.ctx);

    const subagentInput: Record<string, unknown> = {
      agent: "feature-builder",
      prompt: "forge:task:demo:1.1",
      keep: true,
    };
    await mock.runBefore({
      tool: "subagent",
      id: "call_sub_1",
      sessionID: "ses_main_01",
      input: subagentInput,
    });
    mock.closeEvents();

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(2);
    expect(calls[0]?.argv).toEqual(["hook", "pre-tool-use", "--agent", "opencode"]);
    expect(calls[0]?.stdinJson).toEqual({
      session_id: "ses_main_01",
      cwd: "/repo/project",
      tool_name: "subagent",
      tool_input: {
        agent: "feature-builder",
        subagent_type: "feature-builder",
        prompt: "forge:task:demo:1.1",
        keep: true,
      },
    });
    expect(calls[1]?.argv).toEqual(["hook", "worker-start", "--agent", "opencode"]);
    expect(calls[1]?.stdinJson).toEqual({
      session_id: "ses_main_01",
      cwd: "/repo/project",
      agent_id: "call_sub_1",
      agent_type: "feature-builder",
    });

    expect(subagentInput).toEqual({
      agent: "feature-builder",
      prompt: "<WORKER_CORE>\n\nEXPANDED_BRIEF",
      keep: true,
    });
    expect("subagent_type" in subagentInput).toBe(false);
  });

  test("execute.before throws immediately on deny, skips worker-start, and never triggers worker-stop", async () => {
    const fakeForge = createFakeForge(tmpDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          permissionDecision: "deny",
          permissionDecisionReason: "SPEC_NOT_APPROVED",
        },
      },
    });

    const mock = createMockOpenCodeCtx({
      ses_main_01: {
        id: "ses_main_01",
        parentID: null,
        location: { directory: "/repo/project" },
      },
    });

    const plugin = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": true,
        "worker-stop": true,
        stop: true,
      },
    });
    await plugin.setup(mock.ctx);

    await expect(
      mock.runBefore({
        tool: "subagent",
        id: "call_deny_1",
        sessionID: "ses_main_01",
        input: { agent: "feature-builder", prompt: "forge:task:demo:1.1" },
      }),
    ).rejects.toThrow("SPEC_NOT_APPROVED");

    await mock.runAfter({
      tool: "subagent",
      id: "call_deny_1",
      sessionID: "ses_main_01",
      input: { agent: "feature-builder", prompt: "forge:task:demo:1.1" },
    });
    mock.closeEvents();

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(1);
    expect(calls[0]?.argv).toEqual(["hook", "pre-tool-use", "--agent", "opencode"]);
  });

  test("four hook switches false and non-target tools produce zero corresponding forge calls", async () => {
    const fakeForge = createFakeForge(tmpDir);
    fakeForge.setResponses({
      "pre-tool-use": {
        hookSpecificOutput: {
          permissionDecision: "allow",
          updatedInput: { prompt: "SHOULD_NOT_APPLY" },
        },
      },
      "worker-start": {
        hookSpecificOutput: {
          additionalContext: "<SHOULD_NOT_PREPEND>",
        },
      },
      "worker-stop": { decision: "block", reason: "unused" },
      stop: { decision: "block", reason: "unused" },
    });

    const mockPreOff = createMockOpenCodeCtx({
      ses_main: { id: "ses_main", location: { directory: "/repo/project" } },
    });
    const pluginPreOff = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": false,
        "worker-start": false,
        "worker-stop": false,
        stop: false,
      },
    });
    await pluginPreOff.setup(mockPreOff.ctx);

    const forgeInput = { slug: "demo" };
    await mockPreOff.runBefore({
      tool: "forge_claim_task",
      id: "c1",
      sessionID: "ses_main",
      input: forgeInput,
    });
    const subInput = { agent: "coder", prompt: "ORIG" };
    await mockPreOff.runBefore({
      tool: "subagent",
      id: "c2",
      sessionID: "ses_main",
      input: subInput,
    });
    await mockPreOff.runAfter({
      tool: "subagent",
      id: "c2",
      sessionID: "ses_main",
      input: subInput,
    });
    mockPreOff.pushEvent({ type: "session.execution.succeeded", sessionID: "ses_main" });
    mockPreOff.closeEvents();

    expect(fakeForge.readCalls()).toHaveLength(0);
    expect(subInput.prompt).toBe("ORIG");
    expect(mockPreOff.prompts).toHaveLength(0);

    const mockWorkOff = createMockOpenCodeCtx({
      ses_main: { id: "ses_main", location: { directory: "/repo/project" } },
    });
    const pluginWorkOff = await loadPluginWithConfig(tmpDir, {
      exe: fakeForge.exe,
      hooks: {
        "pre-tool-use": true,
        "worker-start": false,
        "worker-stop": false,
        stop: false,
      },
    });
    await pluginWorkOff.setup(mockWorkOff.ctx);

    await mockWorkOff.runBefore({
      tool: "read",
      id: "c3",
      sessionID: "ses_main",
      input: { path: "README.md" },
    });
    const subInput2 = { agent: "coder", prompt: "ORIG_2" };
    await mockWorkOff.runBefore({
      tool: "subagent",
      id: "c4",
      sessionID: "ses_main",
      input: subInput2,
    });
    mockWorkOff.closeEvents();

    const calls = fakeForge.readCalls();
    expect(calls).toHaveLength(1);
    expect(calls[0]?.argv).toEqual(["hook", "pre-tool-use", "--agent", "opencode"]);
    expect(subInput2.prompt).toBe("SHOULD_NOT_APPLY");
  });
});
