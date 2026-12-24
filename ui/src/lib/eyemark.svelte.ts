// The Cull screen's eye mark (plan cull-two-piles, Task 9): E then a click, a drag of the eye box
// or in the lens, Alt+arrows, and Engine's eye all save the same mark (`markEye`, or `clearEye` to
// take it off; undoable), after the decisions already on their way. The photo shows the mark at
// once; once it is saved the engine measures the eye again (the photo is flagged as re-measuring
// until the new result is read). Alt+arrows wait for the next press before saving, so a held key
// is one mark and one undo; anything else Cull does saves them first (`flush`). Cull hands it what
// it needs through `EyeHost`, as PileKeys.

import * as api from "./api";
import type { PhotoSummary } from "./api";
import { sameEye } from "./cull";
import { nudge } from "./viewer/geometry";

export interface EyeHost {
  /** The frame on screen. */
  current(): PhotoSummary | null;
  /** A photo as Cull has it now. */
  photo(id: number): PhotoSummary | undefined;
  /** The engine's eye on the frame on screen as shown (none while it is measured again). */
  detected(): [number, number] | null;
  /** The frame on screen's size in sensor pixels, once its raw is shown (in mock mode, the picture's). */
  sensor(): [number, number] | null;
  replace(p: PhotoSummary): void;
  /** Runs `job` after the decisions already on their way. */
  enqueue<T>(job: () => Promise<T>): Promise<T>;
  /** The mark was saved: the engine measures the photo again. */
  saved(photo: number): void;
  failed(message: string): void;
}

/** How long Alt+arrows wait for the next press before the mark is saved. */
const NUDGE_MS = 400;
/** One Alt+arrow, in sensor pixels on screen. */
const NUDGE_PX = 4;

type Eye = [number, number] | null;

export class EyeMarks {
  private host: EyeHost;
  /** Alt+arrows not saved yet: the photo, its eye now, and the eye it had before the first press. */
  private nudging: { id: number; eye: [number, number]; before: Eye; timer: ReturnType<typeof setTimeout> } | null = null;
  /** Photos whose mark is on its way to the catalog. */
  private saving = new Map<number, number>();

  constructor(host: EyeHost) {
    this.host = host;
  }

  /** The eye moved on the big photo (stored fractions): saved once the drag is let go, or on E's click. */
  moved(x: number, y: number, done: boolean) {
    const p = this.host.current();
    if (!done || !p) return;
    this.flush();
    this.show(p, [x, y]);
    this.save(p.id, [x, y], p.eye);
  }

  /** "Engine's eye": the mark comes off, and the engine measures its own eye again. */
  reset() {
    const p = this.host.current();
    if (!p || p.eye === null) return;
    this.flush();
    this.show(p, null);
    this.save(p.id, null, p.eye);
  }

  /** Alt+arrows: the eye (the mark, else the engine's) moves `NUDGE_PX` sensor pixels on screen, turned through the orientation. */
  nudge(dx: number, dy: number) {
    const p = this.host.current();
    const at = p?.eye ?? this.host.detected();
    const size = this.host.sensor();
    if (!p || !at || !size) return;
    const eye = nudge(p.orientation, size[0], size[1], at, dx * NUDGE_PX, dy * NUDGE_PX);
    const before = this.nudging?.id === p.id ? this.nudging.before : p.eye;
    if (this.nudging && this.nudging.id !== p.id) this.flush();
    if (this.nudging) clearTimeout(this.nudging.timer);
    this.nudging = { id: p.id, eye, before, timer: setTimeout(() => this.flush(), NUDGE_MS) };
    this.show(p, eye);
  }

  /** Saves the eye Alt+arrows moved, now: before anything else goes to the catalog. */
  flush() {
    const n = this.nudging;
    if (!n) return;
    clearTimeout(n.timer);
    this.nudging = null;
    this.save(n.id, n.eye, n.before);
  }

  /** The photo's mark isn't saved yet (nudged, or on its way): its engine result is about to be cleared. */
  busy(photo: number): boolean {
    return this.nudging?.id === photo || this.saving.has(photo);
  }

  private show(p: PhotoSummary, eye: Eye) {
    this.host.replace({ ...p, eye });
  }

  /**
   * Saves `photo`'s mark (null takes it off). Refused, the photo shows the eye it had. An eye that
   * didn't change (Alt+arrows held against the image's edge, a drag let go where it began) saves
   * nothing, so nothing is measured again.
   */
  private save(photo: number, eye: Eye, before: Eye) {
    if (sameEye(eye, before)) {
      const now = this.host.photo(photo);
      if (now && !sameEye(now.eye, before)) this.host.replace({ ...now, eye: before });
      return;
    }
    this.saving.set(photo, (this.saving.get(photo) ?? 0) + 1);
    const done = () => {
      const n = (this.saving.get(photo) ?? 1) - 1;
      if (n > 0) this.saving.set(photo, n);
      else this.saving.delete(photo);
    };
    this.host
      .enqueue(() => (eye ? api.markEye(photo, eye[0], eye[1]) : api.clearEye(photo)))
      .then(() => {
        done();
        this.host.saved(photo);
      })
      .catch((e) => {
        done();
        this.host.failed(e instanceof Error ? e.message : String(e));
        const now = this.host.photo(photo);
        if (now && sameEye(now.eye, eye)) this.host.replace({ ...now, eye: before });
      });
  }
}
