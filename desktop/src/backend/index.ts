import { BrowserBackend } from "./browser";
import { TauriBackend } from "./tauri";
import type { Backend } from "./types";

export * from "./types";

/** The Rust backend inside the desktop app; a JavaScript stand-in in a plain browser. */
export const backend: Backend =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window ? new TauriBackend() : new BrowserBackend();
