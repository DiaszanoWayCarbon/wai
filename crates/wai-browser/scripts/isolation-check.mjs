#!/usr/bin/env node
// S1: two pages of one CEF keep separate cookies (one in-memory request context each).
// Usage: node isolation-check.mjs <debug_port>   (run the spike with SPIKE_VIEWS=2)
import { createServer } from "node:http";

const port = process.argv[2];
if (!port) {
  console.error("usage: isolation-check.mjs <debug_port>");
  process.exit(2);
}

function fail(why) {
  console.error(`FAIL: ${why}`);
  process.exit(1);
}
setTimeout(() => fail("timed out after 60 s"), 60_000).unref();

const server = createServer((_, res) => res.end("<html>ok</html>"));
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const site = `http://127.0.0.1:${server.address().port}/`;

const pages = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).filter(
  (t) => t.type === "page",
);
if (pages.length !== 2) fail(`expected 2 pages, found ${pages.length}`);

async function session(url) {
  const ws = new WebSocket(url);
  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = () => reject(new Error(`cannot connect to ${url}`));
  });
  let nextId = 1;
  const pending = new Map();
  ws.onmessage = (e) => {
    const msg = JSON.parse(e.data);
    pending.get(msg.id)?.(msg);
    pending.delete(msg.id);
  };
  const call = (method, params) =>
    new Promise((resolve) => {
      const id = nextId++;
      pending.set(id, resolve);
      ws.send(JSON.stringify({ id, method, params }));
    });
  return { ws, call };
}

async function cookieAfter(target, expression) {
  const { ws, call } = await session(target.webSocketDebuggerUrl);
  await call("Page.navigate", { url: site });
  await new Promise((r) => setTimeout(r, 1000));
  const res = await call("Runtime.evaluate", { expression, returnByValue: true });
  ws.close();
  if (res.error || res.result.exceptionDetails) fail(JSON.stringify(res.error ?? res.result));
  return res.result.result.value;
}

const first = await cookieAfter(pages[0], 'document.cookie = "wai=1"; document.cookie');
const second = await cookieAfter(pages[1], "document.cookie");
server.close();
if (first !== "wai=1") fail(`first page cookie: ${JSON.stringify(first)}`);
if (second !== "") fail(`second page sees ${JSON.stringify(second)}`);
console.log("ok");
process.exit(0);
