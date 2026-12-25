// The problems log, the page's side: an error nothing caught and a command that failed,
// posted to the host's `POST /problem` (problems.rs), which keeps them in a file on this computer.
// Never an error's message: it can name a photo, an event or a folder. No imports, so the tests run
// it under node.

export interface Problem {
  kind: "page" | "command";
  /** `index-Bx3_k.js:12:340`, or `unknown`; a command's name. */
  place: string;
  /** The error's type. */
  what?: string;
  /** Windows' error number, when the message gives one. */
  code?: number;
}

const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Where an error came from: the first script named in its stack, else the event's own. */
export function pagePlace(stack: string | undefined, file?: string, line?: number, column?: number): string {
  const inStack = stack?.match(/\/([\w.-]+\.(?:js|ts|svelte))(?:\?[^:\s)]*)?:(\d+):(\d+)/);
  if (inStack) return `${inStack[1]}:${inStack[2]}:${inStack[3]}`;
  const script = file?.split(/[?#]/)[0].split("/").pop() ?? "";
  return /^[\w.-]+\.(js|ts|svelte)$/.test(script) ? `${script}:${line ?? 0}:${column ?? 0}` : "unknown";
}

export function pageProblem(error: unknown, file?: string, line?: number, column?: number): Problem {
  const e = error instanceof Error ? error : null;
  return { kind: "page", place: pagePlace(e?.stack, file, line, column), what: e?.name ?? "Error" };
}

export function commandProblem(command: string, error: unknown): Problem {
  const code = String(error).match(/\(os error (\d+)\)/);
  return { kind: "command", place: command, ...(code && { code: Number(code[1]) }) };
}

function post(p: Problem) {
  if (!inApp) return;
  fetch("http://pickadee.localhost/problem", { method: "POST", body: JSON.stringify(p) }).catch(() => {
    // The log is best effort.
  });
}

/** Errors just posted as a command's: left uncaught, they are no second problem. */
const posted = new WeakSet<object>();
const postedText = new Set<string>();

export function commandFailed(command: string, error: unknown) {
  if (typeof error === "object" && error !== null) posted.add(error);
  else {
    const text = String(error);
    postedText.add(text);
    setTimeout(() => postedText.delete(text), 1000);
  }
  post(commandProblem(command, error));
}

/** Notes what nothing caught, from here on. */
export function watchPage() {
  addEventListener("error", (e) => {
    if (e instanceof ErrorEvent) post(pageProblem(e.error, e.filename, e.lineno, e.colno));
  });
  addEventListener("unhandledrejection", (e) => {
    const known = typeof e.reason === "object" && e.reason !== null ? posted.has(e.reason) : postedText.has(String(e.reason));
    if (!known) post(pageProblem(e.reason));
  });
}
