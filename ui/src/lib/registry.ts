// What a command is, and what finds, checks and runs one by its id: Cull's list (commands.ts) and the
// app's (appcommands.ts) are both made of these. The rules: AGENTS.md, Commands.

/** One setting of a command. */
export interface Param {
  type: "integer" | "number" | "text" | "boolean" | "integers" | "texts";
  about: string;
  /** The only values it takes. */
  of?: readonly (string | number)[];
  min?: number;
  max?: number;
  /** May be left out. */
  optional?: true;
}
export type Params = Record<string, unknown>;

/** Key presses, as `press` writes them, with what each gives the command. */
export type Keys = Record<string, Params>;
type ByView<V extends string> = Partial<Record<V | "any", Keys>>;

/** Null once a command ran, else why it did nothing. A promise when it takes a while. */
export type Answer = string | null | Promise<string | null>;
type Said = string | null | undefined;

export interface Command<H, V extends string> {
  id: string;
  /** Its name on the screens. */
  label: string;
  /** The views it works in. */
  views: readonly V[];
  params?: Record<string, Param>;
  /** Its keys, by view: the ones the key lists show. `any`: in all of them. */
  keys?: ByView<V>;
  /** Other keys that do the same, which no list shows. */
  also?: ByView<V>;
  /** A held key runs it once: its repeats would act on what shows next. */
  once?: true;
  /** Why it can't run now; null when it can. */
  off?: (h: H) => string | null;
  /** Its own run says on screen why it can't, so a key or a button runs it even then. */
  says?: true;
  /** Returns why it did nothing, if it did. `p` is checked against `params` first. */
  run: (h: H, p: any) => Said | Promise<Said | void>;
}

type Found<H, V extends string> = { command: Command<H, V>; params: Params } | null;
type Press = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;

const NAMES: Record<Param["type"], [type: string, name: string]> = {
  integer: ["number", "a number"],
  number: ["number", "a number"],
  text: ["string", "text"],
  boolean: ["boolean", "true or false"],
  integers: ["number", "a number"],
  texts: ["string", "text"],
};

/** What is wrong with a command's settings; null when nothing is. */
export function wrongParams(c: { id: string; params?: Record<string, Param> }, p: Params): string | null {
  const known = c.params ?? {};
  for (const k of Object.keys(p)) if (!Object.hasOwn(known, k)) return `${c.id} has no ${k}.`;
  for (const [k, spec] of Object.entries(known)) {
    const v = p[k];
    if (v === undefined) {
      if (spec.optional) continue;
      return `${c.id} needs ${k}.`;
    }
    const list = spec.type === "integers" || spec.type === "texts";
    if (list !== Array.isArray(v)) return `${k} is ${list ? "a list" : "one value"}.`;
    const [type, name] = NAMES[spec.type];
    for (const one of list ? (v as unknown[]) : [v]) {
      if (typeof one !== type || (type === "number" && !Number.isFinite(one))) return `${k} is ${name}.`;
      if (spec.type.startsWith("integer") && !Number.isInteger(one)) return `${k} is a whole number.`;
      if (spec.of && !spec.of.includes(one as string | number)) return `${k} is one of ${spec.of.join(", ")}.`;
      if ((spec.min !== undefined && (one as number) < spec.min) || (spec.max !== undefined && (one as number) > spec.max)) return `${k} is out of range.`;
    }
  }
  return null;
}

/** A key press as the lists write it: "k", "shift+k", "ctrl+z", "alt+ArrowLeft". */
export function press(e: Press): string {
  const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  return (e.ctrlKey || e.metaKey ? "ctrl+" : e.altKey ? "alt+" : "") + (e.shiftKey ? "shift+" : "") + k;
}

/** A list of commands, all acting through one kind of host. */
export class CommandList<H extends { readonly view: string }, V extends string> {
  readonly all: readonly Command<H, V>[];
  private byId: Map<string, Command<H, V>>;
  private keys = new Map<string, Found<H, V>>();
  private names: Partial<Record<string, string>>;

  /** `names`: the views' names as people read them, where the id isn't one. */
  constructor(all: readonly Command<H, V>[], names: Partial<Record<string, string>> = {}) {
    this.all = all;
    this.names = names;
    this.byId = new Map(all.map((c) => [c.id, c]));
    for (const c of all)
      for (const by of [c.keys, c.also])
        for (const [view, keys] of Object.entries(by ?? {}) as [string, Keys][])
          for (const [k, params] of Object.entries(keys)) this.keys.set(`${view} ${k}`, { command: c, params });
  }

  get(id: string): Command<H, V> | undefined {
    return this.byId.get(id);
  }

  /** Why a command can't run now; null when it can. */
  whyNot(h: H, c: Command<H, V>): string | null {
    const name = (v: string) => this.names[v] ?? v;
    if (!c.views.includes(h.view as V)) return `${c.label} works in ${c.views.map(name).join(" and ")}, not in ${name(h.view)}.`;
    return c.off?.(h) ?? null;
  }

  /** Runs a command by its id. */
  run(h: H, id: string, p: Params = {}): Answer {
    const c = this.byId.get(id);
    if (!c) return `There is no command ${id}.`;
    const wrong = wrongParams(c, p);
    if (wrong) return wrong;
    const why = this.whyNot(h, c);
    if (why && !(c.says && c.views.includes(h.view as V))) return why;
    const said = c.run(h, p);
    return said instanceof Promise ? said.then((s) => s ?? null, (e) => (e instanceof Error ? e.message : String(e))) : (said ?? why);
  }

  /** What exactly this press runs in a view ("any": in every one), or null. */
  exact(view: V | "any", pressed: string): Found<H, V> {
    return this.keys.get(`${view} ${pressed}`) ?? null;
  }

  /**
   * What a key press runs in a view, or null. Shift counts only where the list says so: some keyboards
   * need it for a digit or a sign. With Ctrl and a letter it is another shortcut (Ctrl+Shift+C).
   */
  of(view: V, e: Press): Found<H, V> {
    const p = press(e);
    const found = this.exact(view, p);
    if (found || !e.shiftKey || /^ctrl\+shift\+[a-z]$/.test(p)) return found;
    return this.exact(view, p.replace("shift+", ""));
  }
}
