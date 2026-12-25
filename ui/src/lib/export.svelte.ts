// Export to: the state the right-click menu, the footer's and the photo view's lists and
// the already-denoised warning share. Cull is the host: it says what to do with the photos an
// export kept (`host`), and shows the line an export leaves (`note`).
import * as api from "./api";
import type { ExportProgram, ExportResult, ExportVersion } from "./api";
import type { ExportHost } from "./commands";
import { croppedText, ebirdText, quickPrograms, sentText } from "./export";
import { shell } from "./shell.svelte";

/** Where a menu or a list opens: at a point (the pointer), or against a button's box. */
export type Anchor =
  | { at: "point"; x: number; y: number }
  /** Under the box (`below`) or over it, its right edge on the box's. */
  | { at: "box"; box: DOMRect; below: boolean };

interface Open {
  /** The whole menu (Export to, quick actions, Show in folder), or Export to's list alone. */
  kind: "menu" | "list";
  anchor: Anchor;
  /** The photos an export acts on (none: Export to is off, as for a photo in _Rejects). */
  photos: number[];
  /** The photos Show in folder shows. */
  folder: number[];
}

interface Host {
  /** The event on screen. */
  readonly event: number;
  /** The event's photos with an animal and no species yet, rejects aside. */
  unsure(): number[];
  /** An export kept these photos; `ids` were asked for (those not in `r.photos` are left to export). */
  sent(r: Pick<ExportResult, "photos">, ids: number[]): void;
}

/** A file Pickadee writes itself: its dialog, before the folder is chosen. */
export type Report = { kind: "ebird" } | { kind: "crops"; photos: number[]; unsure: number[] };

class Exporter {
  open: Open | null = $state(null);
  /** The programs, as last listed. */
  programs: ExportProgram[] = $state([]);
  /** How many of the open menu's photos have a denoised version. */
  denoised = $state(0);
  /** The Denoised / Original switch once the user touched it; null: each program follows its memory. */
  chose: ExportVersion | null = $state(null);
  /** The warning: a denoiser would get denoised versions. */
  ask: { program: ExportProgram; photos: number[]; denoised: number } | null = $state(null);
  busy = $state(false);
  /** The dialog of a file export. */
  report: Report | null = $state(null);
  /** The line the last export left, or why it failed. */
  note: { text: string; error: boolean } | null = $state(null);
  host: Host | null = null;

  /** The quick actions: the two programs exported to most. */
  get quick(): ExportProgram[] {
    return quickPrograms(this.programs);
  }

  /** Lists the programs for `photos` (an event's first photos will do: the list goes by file type). */
  async load(photos: number[]) {
    try {
      const l = await api.exportPrograms(photos);
      this.programs = l.programs;
      return l;
    } catch {
      return null;
    }
  }

  /** Opens the menu or the list; the programs and the denoised count are read for these photos. */
  show(kind: Open["kind"], anchor: Anchor, photos: number[], folder: number[] = photos) {
    this.open = { kind, anchor, photos, folder };
    this.chose = null;
    this.denoised = 0;
    this.note = null;
    const opening = ++this.opened;
    if (photos.length === 0) return;
    this.load(photos).then((l) => {
      // Still this opening: a menu opened since has its own count coming.
      if (l && this.open && this.opened === opening) this.denoised = l.denoised;
    });
  }

  close() {
    this.open = null;
  }

  /** Counts the openings, so a late answer for an earlier one is dropped. */
  private opened = 0;

  /**
   * Exports `photos` to `program`. `version` is the user's choice (the switch, the warning's
   * answer), remembered for the program; null follows its memory, and may come back asking.
   * Returns null, or why nothing went.
   */
  async run(program: ExportProgram, photos: number[], version: ExportVersion | null): Promise<string | null> {
    if (this.busy) return "An export is running.";
    if (photos.length === 0) return "There is no photo to export.";
    this.close();
    this.busy = true;
    this.note = null;
    try {
      const r = await api.exportTo(program.id, photos, version);
      if (r.asked) {
        this.ask = { program, photos, denoised: r.denoised };
        shell.exportAsk = true;
        return null;
      }
      this.note = { text: sentText(r, program.name), error: false };
      this.host?.sent(r, photos);
      // The counts changed: the quick actions may have too.
      this.load(photos);
      return null;
    } catch (e) {
      return this.failed(e);
    } finally {
      this.busy = false;
    }
  }

  /** The line says why; returned too. */
  private failed(e: unknown): string {
    this.note = { text: String(e), error: true };
    return this.note.text;
  }

  /** The warning's answer: a version, or null to send nothing. */
  async answer(version: ExportVersion | null): Promise<string | null> {
    const a = this.ask;
    this.ask = null;
    shell.exportAsk = false;
    return a && version ? this.run(a.program, a.photos, version) : null;
  }

  /** Opens a file export's dialog. */
  offer(report: Report) {
    this.close();
    this.report = report;
    shell.exportAsk = true;
  }

  offerCrops(photos: number[]) {
    this.offer({ kind: "crops", photos, unsure: this.host?.unsure() ?? [] });
  }

  dismiss() {
    this.report = null;
    shell.exportAsk = false;
  }

  /** Asks for the folder, then writes; a cancelled folder dialog writes nothing. */
  async write(job: (folder: string) => Promise<string>): Promise<string | null> {
    this.dismiss();
    if (this.busy) return "An export is running.";
    this.busy = true;
    this.note = null;
    try {
      const folder = await api.exportFolder();
      if (folder === null) return "No folder was chosen.";
      this.note = { text: await job(folder), error: false };
      return null;
    } catch (e) {
      return this.failed(e);
    } finally {
      this.busy = false;
    }
  }

  async ebird(): Promise<string | null> {
    const event = this.host?.event;
    return event === undefined ? "No event is open." : this.write(async (folder) => ebirdText(await api.exportEbird(event, folder)));
  }

  crops(photos: number[]) {
    return this.write(async (folder) => {
      const r = await api.exportCrops(photos, folder);
      this.host?.sent(r, photos);
      if (r.failed.length && !r.written) throw new Error(r.failed.join("; "));
      return croppedText(r);
    });
  }

  /** "Choose a program…": the program picked is exported to at once, and stays in the list. */
  async choose(photos: number[], version: ExportVersion | null): Promise<string | null> {
    this.close();
    try {
      const p = await api.exportChoose();
      return p ? await this.run(p, photos, version) : "No program was chosen.";
    } catch (e) {
      return this.failed(e);
    }
  }

  showInFolder(photos: number[]): Promise<string | null> {
    this.close();
    return api.showInFolder(photos).then(
      () => null,
      (e) => this.failed(e),
    );
  }

  /** The dialog's own Choose folder…: the checklist, or the crops of the chosen photos or the unsure ones. */
  async writeReport(unsure: boolean): Promise<string | null> {
    const r = this.report;
    if (!r) return "No export waits for a folder.";
    return r.kind === "ebird" ? this.ebird() : this.crops(unsure ? r.unsure : r.photos);
  }

  /** What Cull's commands do with it (commands.ts, ExportHost). */
  readonly commands: ExportHost = (() => {
    const self = this;
    return {
      get busy() {
        return self.busy;
      },
      get asking() {
        return self.ask ? "version" : self.report ? "file" : null;
      },
      get programs() {
        return self.programs;
      },
      to: (id, photos, version) => self.run(self.programs.find((p) => p.id === id)!, photos, version),
      choose: (photos, version) => self.choose(photos, version),
      crops: (photos) => self.offerCrops(photos),
      ebird: () => self.offer({ kind: "ebird" }),
      answer: (version) => (self.report ? (self.dismiss(), Promise.resolve(null)) : self.answer(version)),
      write: (unsure) => self.writeReport(unsure),
    } satisfies ExportHost;
  })();
}

export const exporter = new Exporter();
