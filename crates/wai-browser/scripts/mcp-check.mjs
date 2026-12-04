#!/usr/bin/env node
// Playwright MCP drives a CEF page over CDP: the spike's, or a wai session's through its proxy.
// Usage: node mcp-check.mjs <debug_port | ws://endpoint>
//   (the spike prints `debug_port=`, and `proxy ws://…` with SPIKE_PROXY=1)
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const arg = process.argv[2];
if (!arg) {
  console.error("usage: mcp-check.mjs <debug_port | ws://endpoint>");
  process.exit(2);
}
const endpoint = /^\d+$/.test(arg) ? `http://127.0.0.1:${arg}` : arg;

const mcp = spawn(
  "npx",
  ["--prefix=/", "-y", "@playwright/mcp@0.0.84", "--cdp-endpoint", endpoint],
  { stdio: ["pipe", "pipe", "inherit"] },
);
const pending = new Map();
let nextId = 1;
createInterface({ input: mcp.stdout }).on("line", (line) => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  pending.get(msg.id)?.(msg);
  pending.delete(msg.id);
});
mcp.on("exit", (code) => fail(`playwright mcp exited (${code})`));
setTimeout(() => fail("timed out after 180 s"), 180_000).unref();

function send(msg) {
  mcp.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...msg }) + "\n");
}

function request(method, params) {
  return new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    send({ id, method, params });
  });
}

function fail(why) {
  console.error(`FAIL: ${why}`);
  mcp.removeAllListeners("exit");
  mcp.kill();
  process.exit(1);
}

async function tool(name, args = {}, expect = []) {
  const res = await request("tools/call", { name, arguments: args });
  if (res.error) fail(`${name}: ${JSON.stringify(res.error)}`);
  const text = (res.result.content ?? []).map((c) => c.text ?? "").join("\n");
  if (res.result.isError) fail(`${name}: ${text}`);
  console.log(`${name}: ${text.split("\n").find((l) => l.trim()) ?? ""}`);
  for (const want of expect) if (!text.includes(want)) fail(`${name}: no "${want}" in\n${text}`);
  return text;
}

await request("initialize", {
  protocolVersion: "2025-06-18",
  capabilities: {},
  clientInfo: { name: "wai-mcp-check", version: "0" },
});
send({ method: "notifications/initialized" });

// Any first page: the spike opens example.com, a pane wai opens for its agent starts blank.
await tool("browser_snapshot");
await tool("browser_navigate", { url: "https://example.org" });
const snapshot = await tool("browser_snapshot", {}, ["Example Domain", "example.org"]);
// The page's link read "More information..." until example.com's 2025 redesign; now "Learn more".
const link = snapshot.match(/link "(More information[^"]*|Learn more)" \[ref=(\w+)\]/);
if (!link) fail(`no "More information" / "Learn more" link in\n${snapshot}`);
await tool("browser_click", { element: `${link[1]} link`, target: link[2] });
const tabs = await tool("browser_tabs", { action: "list" });
const listed = tabs.split("\n").filter((l) => /^- \d+:/.test(l.trim())).length;
if (listed !== 1) fail(`expected one tab, got ${listed} in\n${tabs}`);

mcp.removeAllListeners("exit");
mcp.kill();
console.log("ok");
process.exit(0);
