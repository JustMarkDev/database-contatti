export { setTimeout as sleep } from "node:timers/promises";
import { setTimeout as sleep } from "node:timers/promises";

export async function until(label, probe, timeout = 20_000) {
  const limit = Date.now() + timeout;
  let last;
  while (Date.now() < limit) {
    try {
      const value = await probe();
      if (value) return value;
    } catch (error) {
      last = error;
    }
    await sleep(100);
  }
  throw new Error(`Tempo scaduto: ${label}${last ? ` (${last.message})` : ""}`);
}

export async function connect(port) {
  const target = await until("finestra dell'app", async () => {
    const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    return list.find((item) => item.type === "page" && item.url.includes("tauri.localhost"));
  });
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  const pending = new Map();
  let paused = null;
  let next = 0;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id) {
      const waiting = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) waiting?.reject(new Error(message.error.message));
      else waiting?.resolve(message.result);
    } else if (message.method === "Fetch.requestPaused" && paused) {
      paused(message.params);
    }
  };
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      pending.set(id, { resolve, reject });
      socket.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (action, ...args) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression: `(${action})(...${JSON.stringify(args)})`,
      awaitPromise: true,
      returnByValue: true,
      userGesture: true,
    });
    if (exceptionDetails) {
      throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    }
    return result.value;
  };
  return {
    send,
    evaluate,
    onPaused: (listener) => {
      paused = listener;
    },
    close: () => socket.close(),
  };
}
