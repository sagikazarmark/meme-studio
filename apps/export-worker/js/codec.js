import init, { export_meme } from "./codec_worker.js";

// Install the handler before loading wasm so the request can't be missed.
self.onmessage = async ({ data }) => {
  try {
    await init();
  } catch {
    self.postMessage("startup");
    return;
  }
  try {
    self.postMessage(await export_meme(data));
  } catch (error) {
    self.postMessage(typeof error === "string" ? error : "compose");
  }
};
