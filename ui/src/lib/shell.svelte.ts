// The app shell's own state (plan shell-a): whether the sidebar is folded, and a request from the
// sidebar for Home's import drawer. The sidebar is open everywhere, culling included (user,
// 2026-11-09), unless the user folds it (Ctrl+B, kept in localStorage). In a window narrower than
// 1280 px an event screen folds it, until the user presses Ctrl+B there. Cull's grid is a screen like
// the others: the sidebar as the user left it (user, 23 Dec 2026: without it the grid felt like a dead
// end). Beside its photo and its videos it starts folded to its icons and covers, which never leave: they
// take little room and keep everything a click away (user, 23 Dec 2026).
// Opened there, it stays, in the next event and after a restart, until the user folds it: a panel
// never opens by itself, and what the user opened is remembered (user, 23 Dec 2026). It sits beside
// Cull and takes its room from it, as on every other screen (user, 22 Dec 2026; it lay over the photo).
// Home also says here whether its import drawer is open (the title bar's buttons and the sidebar
// sit outside the drawer's veil and are disabled meanwhile) and how many events there are (the
// sidebar's count).
// The sidebar's width is the user's too: dragged by its edge, kept in localStorage.
import * as api from "./api";
import { SIDE_DEFAULT, sideWidth } from "./layout";
import { cullBar } from "./cullbar.svelte";
import { EVENT_SCREENS, router } from "./router.svelte";

const NARROW = 1280;

const KEY = "pickadee.sidebar";
/** The sidebar beside Cull's photo and videos. */
const CULL_KEY = "pickadee.sidebar.cull";

const WIDTH_KEY = "pickadee.sidebar.width";

function readWidth(): number {
  try {
    return sideWidth(localStorage.getItem(WIDTH_KEY));
  } catch {
    return SIDE_DEFAULT;
  }
}

function readChoice(key = KEY): "open" | "folded" | null {
  try {
    const v = localStorage.getItem(key);
    return v === "open" || v === "folded" ? v : null;
  } catch {
    return null;
  }
}

class Shell {
  choice: "open" | "folded" | null = $state(readChoice());
  /** The sidebar beside Cull's photo and videos: folded until the user opens it there. */
  cullChoice: "open" | "folded" | null = $state(readChoice(CULL_KEY));
  /** The user pressed Ctrl+B while the narrow-window rule applied: it no longer folds for them. */
  narrowOverride = $state(false);
  width = $state(typeof window === "undefined" ? 1440 : window.innerWidth);
  /** The open sidebar's width, px. */
  sideW = $state(readWidth());
  /** Its edge is being dragged: the width follows the pointer without easing. */
  sizing = $state(false);
  /** A card the sidebar asked Home to open the import drawer for; Home takes it and clears it. */
  importCard: string | null = $state(null);
  /** Home's import drawer is open. */
  drawerOpen = $state(false);
  /** Home's "Add a folder" dialog is open. */
  folderOpen = $state(false);
  /** "Remove from Pickadee?" is asked (removal.svelte.ts). */
  removeOpen = $state(false);
  /** "Locate folder" is open (relinking.svelte.ts). */
  locateOpen = $state(false);
  /** An export asks which version goes (export.svelte.ts). */
  exportAsk = $state(false);
  /** Every event, Pickadee's and those found on the NAS, as Home last read them or `recount` last
   * counted them; null until then. */
  eventCount: number | null = $state(null);
  /** The first run has just ended ("Go to Events"): Home takes the focus once it shows, on its
   * search field, else its heading, so it isn't left on the page's body. */
  arriving = $state(false);

  /** The import drawer, the folder dialog or the removal's question veils the page: the title
   * bar's search and gear and the sidebar take no clicks, and only Ctrl+B of the shortcuts works. */
  get veiled(): boolean {
    return this.drawerOpen || this.folderOpen || this.removeOpen || this.locateOpen || this.exportAsk;
  }

  /** The narrow-window rule: an event screen in a window under 1280 px. */
  private get narrowEvent(): boolean {
    return this.width < NARROW && EVENT_SCREENS.includes(router.screen) && !this.narrowOverride;
  }

  get folded(): boolean {
    return (this.inCull ? this.cullChoice !== "open" : this.choice === "folded") || this.narrowEvent;
  }

  /** In Cull's photo or videos, not its grid. */
  private get inCull(): boolean {
    return router.screen === "cull" && cullBar.host !== null && cullBar.host.view !== "grid";
  }

  /** Ctrl+B and the sidebar's fold button: fold it, or open it. Folded by the narrow-window rule, it opens here
   * at once; if it was also folded by choice, the choice becomes "open" (the user opened it). */
  toggleFold() {
    if (this.narrowEvent) {
      this.narrowOverride = true;
      if (this.inCull ? this.cullChoice !== "open" : this.choice === "folded") this.save("open");
      return;
    }
    this.save(this.folded ? "open" : "folded");
  }

  private save(choice: "open" | "folded") {
    const cull = this.inCull;
    if (cull) this.cullChoice = choice;
    else this.choice = choice;
    try {
      localStorage.setItem(cull ? CULL_KEY : KEY, choice);
    } catch {
      /* storage unavailable: the choice lasts this session */
    }
  }

  /** Sets the sidebar's width (held to its limits); `keep` saves it, at the end of a drag. */
  resize(px: number, keep = false) {
    this.sideW = sideWidth(px);
    if (!keep) return;
    try {
      localStorage.setItem(WIDTH_KEY, String(this.sideW));
    } catch {
      /* storage unavailable: the width lasts this session */
    }
  }

  /** Counts the events again (the NAS found some): the catalog counts them
   * (`event_count`), no cards are built. */
  recount() {
    api
      .eventCount()
      .then((n) => (this.eventCount = n))
      .catch(() => {});
  }
}

export const shell = new Shell();

if (typeof window !== "undefined") {
  window.addEventListener("resize", () => {
    shell.width = window.innerWidth;
    if (shell.width >= NARROW) shell.narrowOverride = false;
  });
}
