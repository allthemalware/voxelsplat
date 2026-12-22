// A render worker: runs render jobs (jobs.js) for the page's pool.

import { createJobs } from "./jobs.js";

const run = createJobs();

function transferables(value, found = new Set()) {
  if (value instanceof ArrayBuffer) found.add(value);
  else if (ArrayBuffer.isView(value)) found.add(value.buffer);
  else if (Array.isArray(value)) value.forEach((v) => transferables(v, found));
  else if (value && typeof value === "object") Object.values(value).forEach((v) => transferables(v, found));
  return [...found];
}

self.onmessage = async ({ data }) => {
  const { id, type, args } = data;
  try {
    const result = await run(type, args);
    self.postMessage({ id, ok: true, result }, transferables(result));
  } catch (error) {
    self.postMessage({ id, ok: false, error: error.message, fatal: Boolean(error.fatal) });
  }
};
