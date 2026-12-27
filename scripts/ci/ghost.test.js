import { test, expect } from "bun:test";
import { EventEmitter } from "node:events";
import { runInNewContext } from "node:vm";

const yaml = await Bun.file(new URL("../../templates/ghost/manifests.yaml", import.meta.url)).text();
const ghost = Bun.YAML.parse(yaml).find(object => object.kind === "StatefulSet");
const setup = ghost.spec.template.spec.initContainers.find(container => container.name === "setup");

for (const existing of [false, true]) {
  test(existing ? "keep the current owner" : "recover after the owner was saved but the reply was lost", async () => {
    let active = existing;
    let stalled = true;
    let done = false;
    let repeated = false;
    const http = {
      request({ method, signal }, receive) {
        const req = new EventEmitter();
        req.end = () => {
          if (stalled) {
            stalled = false;
            signal?.addEventListener("abort", () => req.emit("error", Error("timeout")));
          } else if (method === "POST") {
            if (active) repeated = true;
            active = true;
            req.emit("error", Error("connection lost"));
          } else {
            const response = new EventEmitter();
            response.statusCode = 200;
            receive(response);
            response.emit("data", JSON.stringify({ setup: [{ status: active }] }));
            response.emit("end");
          }
        };
        return req;
      },
    };
    const fs = { writeFileSync(path) { done = path === "/run/setup/done" && active; } };
    const result = runInNewContext(setup.command[2], {
      require: name => ({ http, fs })[name],
      process: { env: {}, on() {}, exit() { throw Error("setup failed"); } },
      setTimeout(fn, ms) { if (ms < 600000) queueMicrotask(fn); },
      setInterval() {},
      clearTimeout() {},
      AbortSignal: {
        timeout(ms) {
          const controller = new AbortController();
          if (ms > 0 && ms <= 10000) queueMicrotask(() => controller.abort());
          return controller.signal;
        },
      },
    });
    await Promise.race([result, new Promise(resolve => setImmediate(resolve))]);
    expect(done).toBe(true);
    expect(repeated).toBe(false);
  });
}
