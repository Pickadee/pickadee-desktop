// Typed Tauri commands and events. Outside the app (vite dev in a browser, headless screenshots)
// every call goes to `mock.ts`, so screens can be built and checked without Rust.

import type { RescanSummary } from "./events";
import * as mock from "./mock";
import { commandFailed } from "./problems";

export interface StepState {
  step: "import" | "analyse" | "cull" | "rejects";
  name: string;
  status: "done" | "current" | "waiting" | "running";
  count: string;
  open: boolean;
  progress: number;
}

export interface EventCard {
  id: number;
  name: string;
  folder: string;
  firstDay: string;
  lastDay: string;
  days: number;
  photos: number;
  keepers: number;
  /** Its clips (video import). */
  videos: number;
  cover: number | null;
  /** EXIF orientation of the cover (1, 3, 6 or 8); its preview JPEG is not turned upright. */
  coverOrientation: number;
  flow: StepState[];
  /** The countries its species are named in (plan 2g). */
  region: EventRegion;
  /** "imported": Pickadee's own; "found": a folder already on the NAS (plan nas-events). */
  origin: "imported" | "found";
  /** Pickadee may write into its folder (sidecars, _Rejects); off for a found event until switched on. */
  writes: boolean;
  /** The engine analyses it: a found one once opened. */
  analyse: boolean;
  /** Its folder is gone from the NAS. */
  missing: boolean;
  /** Its folder isn't there because its drive or share doesn't answer. `missing` is then true too. */
  away: boolean;
  /** Where its folder may be now. `folder` is relative to the library when inside it, else whole. */
  offer: { id: number; folder: string; matched: number; total: number } | null;
  /** When a found event's photos were last read (RFC 3339); null before the first read. */
  readAt: string | null;
}

// An event of Pickadee's own with nothing in it yet: defined in library.ts, which the UI tests load
// under node.
export { isEmpty } from "./library";
// What "Rescan folders" changed: defined in events.ts, which the UI tests load under node.
export type { RescanSummary } from "./events";

/** What Home shows of the NAS's events (`nas-scan`). */
export interface NasStatus {
  /** The event being read: its new photos read so far. */
  reading: { event: number; name: string; done: number; total: number } | null;
  /** Events still to read in this round, of `eventsTotal`. */
  eventsLeft: number;
  eventsTotal: number;
  /** The NAS couldn't be listed. */
  offline: boolean;
  /** Its folders are being listed. */
  looking: boolean;
  /** Found events in the catalog. */
  found: number;
}

/** An event's countries for naming species (plan 2g). */
export interface EventRegion {
  codes: string[];
  /** "you": set here (no codes: none by choice); "name": guessed from the event's name; "none". */
  source: "you" | "name" | "none";
  /** For a guess: `"Tanzania" in the name`. */
  why: string | null;
  /** For a guess, the rule that made it: "country", "place", "words" or "town". */
  rule?: string | null;
}

export interface Country {
  code: string;
  name: string;
  taxa: number;
  /** The last day of the latest event in this country, or null. */
  used: string | null;
}

export interface RegionSet {
  card: EventCard;
  changed: number;
}

export interface Checkpoint {
  event: number;
  step: string;
  photo: number | null;
  filter: string;
  zoom: "fit" | "eye";
  comparePin: number | null;
}

export interface HomeData {
  events: EventCard[];
  resume: Checkpoint | null;
  /** Events that followed their folder by themselves, newest first, until the line is closed. */
  followed: { id: number; event: number; name: string; folder: string }[];
}

/** "Locate folder": the folders under one, and the way there. */
export interface LocateListing {
  /** From the library, or from "This computer", down to this folder. `path` null: the list of drives. */
  trail: { name: string; path: string | null }[];
  path: string | null;
  folders: { name: string; path: string; event: EventRef | null }[];
}

export interface LocateCheck {
  photos: number;
  photosTotal: number;
  videos: number;
  videosTotal: number;
  /** The event that has this folder already: the two become one. */
  joins: string | null;
  /** Why it can't be relinked here, in one sentence, else null. */
  refusal: string | null;
}

export interface LibraryCheck {
  total: number;
  same: number;
  elsewhere: number;
  missing: string[];
}

/** The event tabs open when Pickadee last ran, left to right; `active` is the one on screen (null: home). */
export interface OpenTabs {
  events: EventCard[];
  active: number | null;
}

export interface Settings {
  library: string;
  data: string;
  iso_cutoff: number;
  accent: string;
  models: string;
  lightroom_library: string;
  /** Where the denoiser writes its DNGs when not inside the event folders; empty: none. */
  dxo_output: string;
  /** Pickadee writes XMP sidecars beside the photos, in every event (Settings, Library). */
  write_sidecars: boolean;
  /** A card's videos are imported with its photos (Settings, Library). */
  import_videos: boolean;
  /** After an import, the photos checked against the library are removed from the card (Settings, Library). */
  clear_card_after_import: boolean;
  /** The languages a species is named in, the main one first: "en", "fr", "zh" (Settings, General;
   * lib/names.ts). */
  species_names: string[];
  /** How many GB of this computer's disk the newest events' copies may take (Settings, Library). */
  local_copies_gb: number;
  suggest: SuggestLines;
}

/** The Keep cut-off and the stars' scores (Settings, General), in percent of the burst's
 * sharpest eye. `keep_from` 0: none is rejected for it. `stars_from`: the lowest for 2, 3, 4 and 5
 * stars; null: no stars are suggested. */
export interface SuggestLines {
  keep_from: number;
  stars_from: number[] | null;
}

export interface HandoffTile { id: number; name: string; iso: number | null; dxo: "auto" | "on" | "off"; stars: number; dng: string | null }
export interface HandoffGroup { event: number; title: string; day: string; photos: HandoffTile[] }
export interface HandoffCounts { waitingDxo: number; backFromDxoToday: number; waitingLightroom: number; inLightroom: number }
export interface HandoffLists {
  waitingDxo: HandoffGroup[];
  waitingLightroom: HandoffGroup[];
  counts: HandoffCounts;
  /** The keepers already in Lightroom, by photo id (Cull's grid tags them). */
  inLightroomIds: number[];
  /** The keepers sent to a program with Export to, by photo id (the grid's Exported filter). */
  exportedIds: number[];
  /**
   * `found`: the lists know what's in Lightroom (read now, or the last good read while "busy").
   * `problem`: "missing" (no library file), "busy" (it wouldn't open now), "changed" (its schema).
   */
  lightroom: { found: boolean; syncedAt: string | null; error: string | null; problem: "missing" | "busy" | "changed" | null };
  unplaced: string[];
  nasOffline: boolean;
}

/** What the first run's Library step shows of a folder (plan shell-a). */
export interface LibraryProbe {
  reachable: boolean;
  /** Its top-level folders that can be events. */
  folders: number;
}

export interface DaySummary {
  day: string;
  photos: number;
  newPhotos: number;
  videos: number;
  newVideos: number;
  /** The day's photos' and videos' bytes. */
  bytes: number;
  event: number | null;
  eventName: string | null;
  /** The day's event when it was shot with other cameras (someone else's card, maybe): the day is
   * a new event unless the user joins it. */
  otherCamera?: OtherCamera | null;
  /** When the first and the last of its new photos were taken, the camera's time ("2026-05-23T09:43:05"). */
  first: string | null;
  last: string | null;
  /** Up to eight of its new photos, spread over the day, a burst counting once. */
  samples: CardSample[];
}

export interface CardSample {
  /** Its place in the card's scan: `cardThumbUrl(scan.id, index)`. */
  index: number;
  captured: string;
}

export interface OtherCamera {
  id: number;
  name: string;
  /** The cameras its photos were shot with. */
  cameras: string[];
  /** The card's cameras that day. */
  cardCameras: string[];
}

/** An event named in the folder dialog. */
export interface EventRef {
  id: number;
  name: string;
  firstDay: string;
  /** Removed from Pickadee. */
  hidden?: boolean;
}

/** An event removed from Pickadee, as Settings lists it. */
export interface RemovedEvent {
  id: number;
  name: string;
  firstDay: string;
  lastDay: string;
  folder: string;
  photos: number;
  origin: "imported" | "found";
  /** When it was removed (RFC 3339). */
  hiddenAt: string;
}

export interface FolderEntry {
  name: string;
  path: string;
  /** The event this folder is already. */
  event: EventRef | null;
}

/** What making a folder an event gives, or why it can't be one. */
export interface FolderPick {
  /** From the folder's name, as found events are named and dated. */
  name: string;
  day: string;
  /** The day comes from the folder's name; else its photos give the days once read. */
  dated: boolean;
  /** The folder is this event already. */
  event: EventRef | null;
  /** The found event whose photos in this folder become the new event's. */
  splits: EventRef | null;
  refusal: string | null;
}

export interface FolderListing {
  root: string;
  path: string;
  /** From the library down to this folder. */
  trail: { name: string; path: string }[];
  folders: FolderEntry[];
  /** This folder as an event; null at the library itself. */
  here: FolderPick | null;
}

/** A camera plugged in by USB in MTP or PTP mode: it has no drive letter, so it can't be
 * read; the sidebar says what to do. */
export interface UsbCamera {
  /** As Windows names it: the camera's model ("ILCE-1M2"). */
  name: string;
  /** Tells one camera from another of the same model. */
  id: string;
  /** Its maker's cameras have a mode that makes them a drive (Mass Storage), offered before a card
   * reader; Canon's and Nikon's don't. */
  massStorage: boolean;
}

export interface CardScan {
  /** The scan the days' samples are in. */
  id: number;
  path: string;
  camera: string | null;
  photos: number;
  newPhotos: number;
  videos: number;
  newVideos: number;
  newBytes: number;
  /** What the new files take in the library: the photos' companion JPGs with them. */
  neededBytes: number;
  /** What clearing the card after the import will read of it; 0 when it won't be cleared. */
  clearBytes: number;
  days: DaySummary[];
}

export interface Choice {
  days: string[];
  name: string;
  join: number | null;
}

export interface ImportProgress {
  card: string;
  /** The event the file is copying into. */
  event: number;
  file: number;
  files: number;
  /** While the clips copy, which one (1-based) of how many; 0 while the photos copy. */
  video: number;
  videos: number;
  bytesDone: number;
  bytesTotal: number;
  current: string;
  /** MB/s (1,000,000 bytes) over the last few seconds; null for the first two seconds. */
  mbs: number | null;
  /** Slow under 50 MB/s, Medium 50 to under 150, Fast 150 and over. */
  speed: ImportSpeed | null;
  /** What holds a slow import back; null when it can't be told. */
  slowSide: SlowSide | null;
  /** Since the import of this card began. */
  elapsedMs: number;
  /** What clearing the card will read of it once the copy is over; 0 when it won't be cleared. */
  clearBytes: number;
}

/** The cards to import (`import-queue`), one after another: the one importing and those after it. */
export interface ImportQueue {
  running: string | null;
  waiting: string[];
}

export type ImportSpeed = "fast" | "medium" | "slow";
export type SlowSide = "usb2" | "card" | "library";

/** The clear after an import (`card-clear`): which photo is being checked. */
export interface CardClear {
  card: string;
  file: number;
  files: number;
  current: string;
  /** The card's bytes before this file, in all, and this file's: it is read in one go. */
  bytesDone: number;
  bytesTotal: number;
  fileBytes: number;
  /** Since the import of this card began, and when its copy was over. */
  elapsedMs: number;
  copiedMs: number;
}

export interface ImportDone {
  card: string;
  imported: number;
  skipped: number;
  videosImported: number;
  videosSkipped: number;
  failed: string[];
  stopped: string | null;
  events: number[];
  safeToEject: boolean;
  /** Photos removed from the card after the import; null when it wasn't cleared. */
  cleared: number | null;
  /** Clips removed from the card; null when it wasn't cleared. */
  videosCleared: number | null;
  /** Photos left on the card by the clear, "path: why". */
  keptOnCard: string[];
  /** Why the clear stopped early, or couldn't start. */
  clearStopped: string | null;
  /** New photos and clips that stayed on the card: the library's disk had no room for them. */
  photosLeft: number;
  videosLeft: number;
}

export interface PhotoSummary {
  id: number;
  name: string;
  original: string;
  /** The camera's local time, "2026-05-23T09:43:05". */
  captured: string | null;
  capturedMs: number | null;
  camera: string | null;
  lens: string | null;
  iso: number | null;
  /** Seconds, "1/2500" or "0.004": shown through `shutter` (format.ts). */
  exposure: string | null;
  fNumber: number | null;
  focalMm: number | null;
  orientation: number;
  af: [number, number] | null;
  burst: number | null;
  /** The file's bytes. */
  size: number;
  location: string;
  verdict: string;
  stars: number;
  /** Reject reasons, e.g. "soft-eye" (see REASONS). */
  reasons: string[];
  /** The DxO switch: "auto", "on" or "off". */
  dxo: string;
  eye: [number, number] | null;
  /** The species keyword written to the sidecar (plan 2f). */
  species: string | null;
}

export type Change =
  | { kind: "verdict"; verdict: "undecided" | "keep" | "reject" }
  | { kind: "stars"; stars: number }
  | { kind: "reasons"; reasons: string[] }
  | { kind: "dxo"; dxo: "auto" | "on" | "off" }
  | { kind: "clear" };

export interface BurstSummary {
  id: number;
  position: number;
  photos: number[];
  decided: number;
  kept: number;
  firstMs: number | null;
}

/** The reject reasons in the decision vocabulary, with their labels, in display order. */
export const REASONS = [
  ["soft", "Soft"],
  ["missed-focus", "Missed focus"],
  ["soft-eye", "Soft eye"],
  ["eye-hidden", "Eye hidden"],
  ["eye-closed", "Eye closed"],
  ["cut-off", "Cut off"],
  ["no-subject", "No subject"],
  ["obstructed", "Obstructed"],
  ["overexposed", "Overexposed"],
  ["underexposed", "Underexposed"],
  ["not-picked", "Not picked"],
] as const;

export interface EngineDevice {
  provider: "directMl" | "cpu";
  name: string;
  nvidia: boolean;
  reason: string | null;
}

/** A photo found by its file name, camera or lens. */
export interface FileHit {
  event: number;
  eventName: string;
  photo: number;
  orientation: number;
  name: string;
  camera: string | null;
  lens: string | null;
}

/** One burst scene search found: its best frame for the query. */
export interface SceneHit {
  event: number;
  eventName: string;
  photo: number;
  /** EXIF orientation, 1 to 8. */
  orientation: number;
  /** Frames in its burst. */
  frames: number;
  score: number;
}

export interface SceneResults {
  /** Best first; only those that look like the query (none when nothing does). */
  hits: SceneHit[];
  /** Frames searched (a few per burst). */
  searched: number;
  /** Measured bursts not embedded yet: they can't be found until they are. */
  waiting: number;
  ms: number;
}

export interface EngineStatus {
  state: "starting" | "running" | "idle" | "restarting" | "stopped" | "";
  device: EngineDevice | null;
  /** The detector the worker loaded (plan 2c), or null. */
  detector: string | null;
  /** Why the worker has no detector. */
  detectorError: string | null;
  /** The eye models the worker loaded (plan 2d). */
  eyeModels: string[];
  /** Why an eye model didn't load. */
  eyeErrors: string[];
  /** The species model the worker loaded (plan 2f), or null. */
  speciesModel: string | null;
  /** Why the worker has no species model. */
  speciesError: string | null;
  /** The scene search model the worker loaded, or null. */
  sceneModel: string | null;
  /** Why the worker has no scene model. */
  sceneError: string | null;
  /** Measured bursts not embedded for scene search yet. */
  sceneWaiting: number;
  /** The app is loading the scene search text model, at start. */
  sceneLoading: boolean;
  /** Photos analysed in this stretch of work: 0 again once nothing waits. */
  analysed: number;
  /** The photos of this stretch: those analysed, those waiting, and those a running import has
   * still to copy. 0 when nothing waits. */
  total: number;
  restarts: number;
  /** The engine version its results are stored with ("facts-6"), for Settings' About. */
  engineVersion: string;
}

export interface EventSummary {
  id: number;
  name: string;
  folder: string;
  firstDay: string;
  lastDay: string;
  photos: number;
}

export interface Suggestion {
  verdict: "keep" | "reject" | "unsure";
  /** Reject: the reasons. Unsure: the reasons it came close to. */
  reasons: string[];
  stars: number;
  why: string[];
}

/** A species name in French and Chinese (plan 2h); null where the sources have none. */
export interface SpeciesNames {
  fr: string | null;
  /** Simplified characters. */
  zh: string | null;
  /** The pinyin of `zh`, with tone marks: "hēi yuān". */
  pinyin: string | null;
}

/** One of the species model's names for the subject (plan 2f). */
export interface Guess {
  /** The keyword: the English name, or the scientific name when there is none. */
  name: string;
  /** "Genus species". */
  scientific: string;
  family: string;
  order: string;
  class: string;
  p: number;
  /** The name in French and Chinese, for display only (plan 2h); absent when the table has none. */
  names?: SpeciesNames | null;
}

export interface Assessment {
  suggestion: Suggestion;
  subjectVsBest: number | null;
  eyeVsBest: number | null;
  eyeVsSubject: number | null;
  subjectVsBackground: number | null;
  eyeSoft: boolean;
  /** The burst's three most likely species, the same on every frame. */
  species: Guess[];
  /** The top one is confident: the engine writes it as the keyword by itself. */
  speciesConfident: boolean;
  /**
   * 1-based place in its burst's order. A frame with facts but measured by neither eye nor subject
   * (no animal found, say) is ranked after the measured ones and placed like them (the pick, a
   * close call or Reject `not-picked`, its doubts kept in `why`; a check's reject keeps its
   * reasons). Null when it is left out of the order: a
   * single, a frame without facts, and every frame of a burst where no frame is measured against
   * the burst (no eye or subject sharpness).
   */
  rank: number | null;
  /** The burst's pick: its first frame in order that no check rejects. */
  pick: boolean;
  /** Keep for every frame no check rejects, the pick and the rest of its burst alike; Reject otherwise. */
  pile: "keep" | "reject";
}

export interface FactsView {
  detector: string | null;
  subject: string | null;
  rule: "af" | "mismatch" | "largest" | null;
  subjectArea: number | null;
  /** The subject's box, x0, y0, x1, y1 as fractions of the stored image; null without an animal. */
  subjectBox: [number, number, number, number] | null;
  edges: string[];
  eyeModel: string | null;
  eyesSeen: number;
  /** Fractions of the stored image. */
  eye: [number, number] | null;
  eyeWindowPx: number | null;
  clippedSubject: number | null;
  /** Judged on the camera's own picture, not on sensor data; `smallJpeg`: too small to judge its sharpness. */
  onJpeg: boolean;
  smallJpeg: boolean;
}

export interface PhotoAssessment {
  photo: number;
  status: "waiting" | "failed" | "done";
  assessment: Assessment | null;
  facts: FactsView | null;
  /** Why the engine couldn't analyse the photo (status "failed"), as it said it. */
  error?: string | null;
  /**
   * UI only (Cull, `mergeAssessments`): the engine is measuring this photo again (its eye mark
   * came, went or was undone) and this is its previous result, kept so its tile stays in its pile.
   */
  remeasuring?: boolean;
  /**
   * UI only (Cull, `mergeAssessments`): another frame of its burst is being measured again, and
   * the engine ranks this one without it meanwhile; this is its result from before, kept.
   */
  held?: boolean;
}

// ----- The life list (plan life-list) ---------------------------------------------------------

/** The life list's groups, in field-guide order; "other" holds keywords that match no taxon. */
export type DexGroup = "birds" | "mammals" | "reptiles" | "amphibians" | "dragonflies" | "other";
export const DEX_GROUPS: DexGroup[] = ["birds", "mammals", "reptiles", "amphibians", "dragonflies", "other"];

export interface GroupTally {
  group: DexGroup;
  seen: number;
  known: number;
}

/** Species seen, against those known (the list plus the seen ones not on it). */
export interface Tally {
  seen: number;
  known: number;
  /** Only the groups with something known. */
  groups: GroupTally[];
}

/** A country the user has been to. */
export interface Place {
  code: string;
  name: string;
  tally: Tally;
  /** Events with photos there. */
  events: number;
  lastDay: string | null;
}

export interface LifeSummary {
  world: Tally;
  /** Photos with a species keyword. */
  photos: number;
  /** The latest visit first. */
  places: Place[];
  /** Sightings on events with no country; null when there are none. */
  unplaced: { tally: Tally; events: number } | null;
}

export type DexShow = "seen" | "left" | "all";
export type DexSort = "number" | "observed" | "recent" | "name";

export interface DexQuery {
  /** "world", "none" (events with no country), or an ISO code. */
  scope: string;
  show: DexShow;
  group: DexGroup | null;
  text: string;
  /** Only species the user confirmed on a photo. */
  confirmedOnly: boolean;
  /** Left to see: only species seen nowhere. */
  newOnly: boolean;
  sort: DexSort;
  offset: number;
  limit: number;
}

/** One species in a scope. */
export interface DexRow {
  key: string;
  /** The world number, or the country number in a country; null when no list has it. */
  number: number | null;
  name: string;
  scientific: string | null;
  family: string | null;
  group: DexGroup;
  names: SpeciesNames | null;
  /** Photographed in the scope. */
  seen: boolean;
  /** Not in the scope, but in these countries ("No country" for events without one). */
  seenElsewhere: string[];
  confirmed: boolean;
  kept: boolean;
  stars: number;
  /** Its photos in the scope. */
  photos: number;
  /** The photo for its card. */
  best: number | null;
  firstDay: string | null;
  lastDay: string | null;
  /** Records in the scope (the world: all countries). */
  observations: number | null;
}

export interface DexPage {
  total: number;
  rows: DexRow[];
}

export interface DexSighting {
  photo: number;
  event: number;
  eventName: string;
  day: string;
  verdict: string;
  stars: number;
  inRejects: boolean;
  byHand: boolean;
}

export interface LivesIn {
  code: string;
  name: string;
  observations: number;
}

export interface DexDetail {
  /** In the world scope. */
  row: DexRow;
  /** As the country `lifeListEntry` was asked for shows it (its number and observations there);
   * null in the world, in No country and for an unknown scope. */
  scopeRow: DexRow | null;
  order: string | null;
  class: string | null;
  /** Latest first. */
  sightings: DexSighting[];
  /** "" (No country) last. */
  seenIn: CountryName[];
  /** The user's places whose list has it, most observed first. */
  livesIn: LivesIn[];
  /** How to tell it, in the scope `lifeListEntry` was asked for. */
  guide: GuideView;
  /** Its pack there, or in the world when the scope hasn't got it; null when it is in none. */
  pack: DexPack | null;
}

/** A pack of species in a scope: a card is collected by any photo of the species there, and
 * gold when one was kept. */
export interface DexPack {
  id: string;
  title: string;
  group: DexGroup;
  /** Its scientific families. */
  families: string[];
  /** "world" or a country code: where it is counted. */
  scope: string;
  /** The regular cards, which complete it, and those of them collected. */
  regular: number;
  collected: number;
  /** The rare cards, which never count against it. */
  rare: number;
  rareCollected: number;
  gold: number;
  /** Up to three photos for its picture. */
  best: number[];
}

/** An open pack: its regular cards by family, then the rare ones. */
export interface DexPackCards {
  pack: DexPack;
  families: { family: string; rows: DexRow[] }[];
  rare: DexRow[];
}

export interface CountryName {
  code: string;
  name: string;
}

// The species guide (plan species-guide): ID notes written by hand, and facts from Wikipedia.

/** A look-alike in a group, or a related species. */
export interface MemberView {
  /** The life list's key (opens its detail); null when no entry has the name. */
  key: string | null;
  /** The guide's name for it when the guide gives one ("Intermediate egret" for the taxa's
   * "Plumed Egret"), else the entry's name, else the scientific name without an entry. */
  name: string;
  names: SpeciesNames | null;
  scientific: string;
  /** For its icon ("other" without an entry). */
  group: DexGroup;
  /** The photo for its portrait when seen. */
  best: number | null;
  /** How it differs from the others in the group ("" for related species). */
  line: string;
  /** Seen anywhere. */
  seen: boolean;
  /** The scope's country lists it; in the world, some country does. An entry no country lists
   * (no open record goes by its name) is here everywhere. */
  here: boolean;
  /** The species the detail is about (highlighted, not clickable). */
  this: boolean;
}

/** Look-alikes, with the order to look at things in. */
export interface GroupView {
  id: string;
  title: string;
  /** The countries it applies in; empty: everywhere. */
  where: CountryName[];
  /** Bullets, in the order to look. */
  tell: string[];
  mistake: string | null;
  remember: string | null;
  /** In the group's order. */
  members: MemberView[];
}

export interface GuideView {
  /** 1 to 3 field marks; empty when the guide has no note. */
  marks: string[];
  remember: string | null;
  /** "Easily confused here with": the groups that apply in the scope, a region's before those for
   * everywhere, each kind by id. */
  groups: GroupView[];
  /** With no group in the scope: up to four of its genus (else family) listed there, most observed
   * first; with fewer than four, those of the genus, then the family, that no country lists. */
  related: MemberView[];
}

export type Iucn = "LC" | "NT" | "VU" | "EN" | "CR" | "EW" | "EX" | "DD";

/** What English Wikipedia says about a species, cut short. */
export interface WikiNote {
  /** The article's title ("Black kite"). */
  title: string;
  url: string;
  /** At most 2 paragraphs, 900 characters in all. */
  lead: string[];
  /** The Description (Identification, Appearance…) section, cut the same way; may be empty. */
  description: string[];
  /** That section's heading. */
  section: string | null;
  /** The IUCN Red List category, from Wikidata. */
  iucn: Iucn | null;
  frUrl: string | null;
  zhUrl: string | null;
}

/** The detail's About section. */
export interface About {
  note: WikiNote | null;
  /** English Wikipedia has no article under that name. */
  missing: boolean;
  /** When what shows was fetched (RFC 3339); null when nothing is kept. */
  fetchedAt: string | null;
  /** Why nothing shows (the internet is needed once, or the error); null whenever a note or
   * "missing" shows, even one kept from before a failed refresh. */
  offline: string | null;
}

export const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inApp) return mock.call<T>(cmd, args);
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    commandFailed(cmd, e);
    throw e;
  }
}

export const home = () => call<HomeData>("home");
export const eventCard = (event: number) => call<EventCard>("event_card_of", { event });
export const events = () => call<EventSummary[]>("events");
export const photos = (event: number) => call<PhotoSummary[]>("photos", { event });
/** `current` is the photo on screen; the engine analyses it next if it is still waiting. */
export const prefetch = (raws: number[], previews: number[], current?: number) =>
  call<void>("prefetch", { raws, previews, current });
export const markEye = (photo: number, x: number, y: number) => call<void>("mark_eye", { photo, x, y });
/** The last checkpoint saved per event this session: a screen opened right after another closed
 * reads what was just saved, not what the catalog had a moment before. */
const lastSaved = new Map<number, Checkpoint>();
/** The event's photos whose files Pickadee found it can't read, as `[id, why]`. */
export const unreadablePhotos = (event: number): Promise<[number, string][]> => call("unreadable_photos", { event });

export const checkpoint = (event: number): Promise<Checkpoint | null> =>
  lastSaved.has(event) ? Promise.resolve({ ...lastSaved.get(event)! }) : call<Checkpoint | null>("checkpoint", { event });
export const saveCheckpoint = (cp: Checkpoint) => {
  lastSaved.set(cp.event, { ...cp });
  return call<void>("save_checkpoint", { cp });
};
/** Scene search: bursts showing `query` (any language), best first, in `event` or every event. */
export const sceneSearch = (query: string, event: number | null) => call<SceneResults>("scene_search", { query, event });
/** The search bar's animals: the first `limit` species seen with a name holding `text`, latest first. */
export const searchAnimals = (text: string, limit: number) => call<DexPage>("search_animals", { text, limit });
/** `limit` photos at most with every word of `text` in their file name, camera or lens, in `event` or every event. */
export const searchFiles = (text: string, event: number | null, limit: number) => call<FileHit[]>("search_files", { text, event, limit });
/** The search bar took the focus: what it answers from is brought up to date. */
export const searchReady = () => call<void>("search_ready");
/** Every site the app connects to, what for and what it sends there (connections.rs). */
export interface Connection {
  what: string;
  sites: string[];
  sent: string;
}
export const connections = () => call<Connection[]>("connections");
/** The last 30 days' delays and errors as text, without names (report.rs). */
export const problemReport = () => call<string>("problem_report");
/** The report last shown, as a file selected in Explorer. */
export const saveProblemReport = () => call<void>("save_problem_report");
export const openTabs = () => call<OpenTabs>("open_tabs");
export const saveOpenTabs = (events: number[], active: number | null) => call<void>("save_open_tabs", { events, active });
export const settings = () => call<Settings>("settings");
export const saveSettings = (s: Settings) => call<void>("save_settings", { settings: s });

// The first run (plan shell-a): a fresh install opens on it.
/** Pickadee has no config file and no event yet: it opens on the first-run setup. */
export const firstRun = () => call<boolean>("first_run");
/** How many event folders `path` has at its top level; not reachable after 15 s. */
export const probeLibrary = (path: string) => call<LibraryProbe>("probe_library", { path });
/** Saves and applies the settings, and starts finding the library's events. */
export const finishFirstRun = (s: Settings) => call<void>("finish_first_run", { settings: s });
export const cards = () => call<string[]>("cards");
/** The cameras plugged in by USB in a mode Pickadee can't read (MTP, PTP), as of the last look. */
export const usbCameras = () => call<UsbCamera[]>("usb_cameras");
export const scanCard = (card: string) => call<CardScan>("scan_card", { card });
export const startImport = (card: string, choices: Choice[]) => call<void>("start_import", { card, choices });
/** Stops the import of a card, or takes it out of the queue while it waits its turn. */
export const cancelImport = (card: string) => call<void>("cancel_import", { card });
export const openEventFolder = (event: number) => call<void>("open_event_folder", { event });
/** Shows the event's videos in Explorer: their Video folder (the event's when several devices have some). */
export const openVideosFolder = (event: number) => call<void>("open_videos_folder", { event });
/** A clip of an event as the Videos view shows it (src-tauri/src/videos.rs `VideoSummary`). */
export interface VideoSummary {
  id: number;
  name: string;
  original: string;
  /** The camera's local wall time, "2026-11-28T08:48:42"; null when unknown. */
  captured: string | null;
  capturedMs: number | null;
  durationMs: number | null;
  size: number;
  camera: string | null;
  lens: string | null;
  hasProxy: boolean;
  origin: "imported" | "found";
  location: "event" | "rejects";
  verdict: "undecided" | "keep" | "reject";
  stars: number;
}
export type { VideoChange } from "./videos";

export const eventVideos = (event: number) => call<VideoSummary[]>("event_videos", { event });
export const decideVideo = (video: number, change: import("./videos").VideoChange) => call<VideoSummary>("decide_video", { video, change });
/** Undo and redo of the event's clip decisions only (photo decisions have their own). */
export const undoVideo = (event: number) => call<VideoSummary[]>("undo_video", { event });
export const redoVideo = (event: number) => call<VideoSummary[]>("redo_video", { event });
export const confirmVideoRejects = (event: number) => call<{ moved: number; markedOnly: number; failed: string[] }>("confirm_video_rejects", { event });
export const restoreVideo = (video: number, verdict: "keep" | "undecided") => call<VideoSummary>("restore_video", { video, verdict });
export const showVideoInFolder = (video: number) => call<void>("show_video_in_folder", { video });
export const openVideoInPlayer = (video: number) => call<void>("open_video_in_player", { video });
/** The clip's format line ("3840×2160 · 50p"), read from its sidecar; null when there is none. */
export const videoFormat = (video: number) => call<string | null>("video_format", { video });
/** Shows a photo's file selected in Explorer. */
export const showPhotoInFolder = (photo: number) => call<void>("show_photo_in_folder", { photo });
export const bursts = (event: number) => call<BurstSummary[]>("bursts", { event });

/** A scene of Cull's grid (scenes.rs): bursts that look alike, named by their most photographed species. */
export interface Scene {
  key: string;
  label: string;
  /** Its bursts, by id, in capture order. */
  bursts: number[];
  /** "HH:MM" of its first and last bursts. */
  from: string;
  to: string;
  /** Bursts the user moved into it. */
  movedIn: number;
  /** A photo of it: where Move to sends bursts. */
  anchor: number;
}
/** The event's scenes; empty until the engine has embedded some of its photos. */
export const eventScenes = (event: number) => call<Scene[]>("event_scenes", { event });
/** The bursts of `photos` go to the scene of `target` (a scene's anchor), or out on their own (null); the scenes after. */
export const moveToScene = (photos: number[], target: number | null) => call<Scene[]>("move_to_scene", { photos, target });
export const decide = (photo: number, change: Change) => call<PhotoSummary>("decide", { photo, change });
/**
 * K and X on a selection (and the inspector's Keep all and Reject all): each photo takes its
 * change, all as one undoable action, so one Ctrl+Z takes the whole move back. The photos are of
 * one event; refused, with nothing changed, otherwise. Returns the photos given, in order.
 */
export const decidePhotos = (changes: [number, Change][]) =>
  call<PhotoSummary[]>("decide_photos", { changes: changes.map(([photo, change]) => ({ photo, change })) });
/**
 * Undo and redo work per event: each tab undoes only its own decisions. They return every photo
 * the undone or redone action changed (Enter on a burst changes several), the first one first.
 */
export const undo = (event: number) => call<PhotoSummary[]>("undo", { event });
export const redo = (event: number) => call<PhotoSummary[]>("redo", { event });
/** `looked`: how many distinct photos Cull showed this session. */
export const cullDone = (event: number, looked: number) => call<void>("cull_done", { event, looked });
/**
 * Enter on a burst: its undecided photos take their piles, as one action. `photos` is the whole
 * burst, in any order, and `piles` the pile each one's tile showed ("keep" or "reject"; a frame decided by
 * hand shows in its decided pile). Only undecided frames are checked against the engine's piles;
 * refused when the burst changed since, and while frames are still being measured.
 */
export const acceptBurst = (photos: number[], piles: ("keep" | "reject")[]) =>
  call<PhotoSummary[]>("accept_burst", { photos, piles });
/** Takes the eye mark off: the engine measures its own eye again. */
export const clearEye = (photo: number) => call<void>("clear_eye", { photo });
/** The engine couldn't analyse the photo: it tries again, next. */
export const analyseAgain = (photo: number) => call<void>("analyse_again", { photo });
export const confirmRejects = (event: number) => call<{ moved: number; failed: string[] }>("confirm_rejects", { event });
/** Brings a photo back (out of `_Rejects` if it was moved), as one undoable decision. */
export const restore = (photo: number, verdict: "keep" | "undecided") => call<PhotoSummary>("restore", { photo, verdict });
/**
 * Restore group on Rejects: rejects still waiting in the event folder take `verdict`, all as one
 * undoable action. All or nothing: refused, with nothing changed, when one of them is in a rejects
 * folder or no longer a reject. Returns the photos given, in order.
 */
export const restoreGroup = (photos: number[], verdict: "keep" | "undecided") =>
  call<PhotoSummary[]>("restore_group", { photos, verdict });
export const engineStatus = () => call<EngineStatus>("engine_status");

/** Whether the library folder (the events folder on the NAS) answers (storage.rs). */
export interface StorageStatus {
  /** "checking" until the first look has answered; "" before the app has looked at all. */
  state: "checking" | "online" | "offline" | "";
  /** The library folder looked at. */
  root: string;
  /** Why it is offline, in a few words. */
  reason: string | null;
  /** When it last went offline or came back, ms since the epoch. */
  sinceMs: number | null;
  /** The disk the folder is on, as last read (it stays while the folder is away); null when it was
   * never read, or gives no size. */
  disk: Disk | null;
}
/** A disk's free space and size, in bytes. */
export interface Disk {
  free: number;
  total: number;
}
export const storageStatus = () => call<StorageStatus>("storage_status");
/** What the newest events' copies on this computer take now (Settings, Library; lib/localcopies.ts). */
export const localCopies = () => call<import("./localcopies").LocalCopiesUse>("local_copies");
/** Looks at the library folder and its disk now and answers with what it found (4 s at most). */
export const libraryDisk = () => call<StorageStatus>("library_disk");
/** An event's bytes on disk and those its rejects take, with what names it. */
export interface EventSize {
  event: number;
  name: string;
  firstDay: string;
  lastDay: string;
  bytes: number;
  rejects: number;
}
/** What the library's events take: photos and videos without their rejects, the rejects, and what
 * was shot in the last 30 days. */
export interface LibrarySizes {
  events: EventSize[];
  photos: number;
  videos: number;
  rejects: number;
  recent: number;
}
export const librarySizes = () => call<LibrarySizes>("library_sizes");
/** In-app updates (update.rs): where the next version is, when Pickadee last looked, and
 * whether it looks at all (not in a developer run). Also sent as `update-status`. */
export type UpdateState =
  | { state: "current" }
  | { state: "checking" }
  | { state: "downloading"; version: string; done: number; total: number }
  | { state: "ready"; version: string; notes: string }
  | { state: "failed"; error: string };
export type UpdateReport = UpdateState & { lookedMs: number | null; enabled: boolean };
/** The models' download (models.rs). Also sent as `models-status`. */
export type ModelsState =
  | { state: "none" }
  | { state: "downloading" }
  | { state: "paused" }
  | { state: "offline" }
  | { state: "full"; need: number; free: number }
  | { state: "damaged"; part: string }
  | { state: "refused" }
  | { state: "unwritable"; error: string }
  | { state: "ready" };
export type ModelsReport = ModelsState & {
  /** False in a developer run: nothing to download from. */
  enabled: boolean;
  /** "animal", "species" and "search", in the order they come; bytes. */
  parts: { part: string; done: number; total: number }[];
  done: number;
  total: number;
  secondsLeft: number | null;
  folder: string;
};
export const modelsStatus = () => call<ModelsReport>("models_status");
/** Starts the download, or goes on with it. */
export const downloadModels = () => call<void>("download_models");
export const pauseModels = () => call<void>("pause_models");
/** Asks for another models folder: one with the models in it, or (`download`) one to download them
 * to. Null when the dialog is closed without a choice. */
export const chooseModelsFolder = (download: boolean) => call<ModelsReport | null>("choose_models_folder", { download });
export const updateStatus = () => call<UpdateReport>("update_status");
/** Looks now (Settings › About's Check now); answers once the look and any download end. */
export const checkForUpdate = () => call<UpdateReport>("check_for_update");
/** Runs the downloaded installer: Pickadee closes and the new version opens. */
export const restartToUpdate = () => call<void>("restart_to_update");
export const assessments = (event: number) => call<PhotoAssessment[]>("assessments", { event });
export const accept = (photo: number) => call<PhotoSummary>("accept", { photo });
/** The user left an event's screens: Training is asked to retrain if photos of it were decided by
 * hand since its last training. Answers at once; the rest runs in the background. */
export const leftEvent = (event: number) => call<void>("left_event", { event });
/** A photo Training asked Desktop to open (`--open-photo` at start), once; null when none. */
export interface OpenPhoto {
  event: number;
  photo: number;
}
export const takeOpenPhoto = () => call<OpenPhoto | null>("take_open_photo");
/** The species keyword, or null to clear it. Undoable. */
export const setSpecies = (photo: number, species: string | null) => call<PhotoSummary>("set_species", { photo, species });

let countryList: Promise<Country[]> | null = null;
/** The picker's countries, fetched once (a failure is not kept). */
export const countries = () =>
  (countryList ??= call<Country[]>("countries").catch((e) => {
    countryList = null;
    throw e;
  }));
/** null goes back to the guess from the name; [] means no region. */
export const setEventRegion = (event: number, codes: string[] | null) =>
  call<RegionSet>("set_event_region", { event, codes }).then((r) => ((countryList = null), r));

// The NAS's events (plan nas-events).
/** Lists the NAS's folders again now and reads every found event. */
export const lookAgain = () => call<void>("look_again");
export const nasStatus = () => call<NasStatus>("nas_status");
/** When the NAS's events were last read (an RFC 3339 time), or null before any read. */
export const nasLastRead = () => call<string | null>("nas_last_read");
/** How many events there are, missing ones included (the sidebar's count). */
export const eventCount = () => call<number>("event_count");
/** An event is opened: a found one is analysed from now on and read first. */
export const openEvent = (event: number) => call<void>("open_event", { event });
/** "Add a folder": the library's folders under `path` (the library itself when null), and what
 * `path` would be as an event. Only reads the NAS. */
export const libraryFolders = (path: string | null) => call<FolderListing>("library_folders", { path });
/** Makes a folder inside the library a found event (read only, nothing on the NAS changes); its id. */
export const addFolderEvent = (path: string) => call<number>("add_folder_event", { path });
/** "Locate folder": path null is the library (or the nearest folder still there of the event's old
 * path), or the drives when `pc`. */
export const locateFolders = (event: number, path: string | null, pc: boolean) => call<LocateListing>("locate_folders", { event, path, pc });
/** How many of the event's files a folder has; slow on a share. */
export const locateCheck = (event: number, path: string) => call<LocateCheck>("locate_check", { event, path });
export const relinkTo = (event: number, path: string) => call<void>("relink_to", { event, path });
export const acceptOffer = (offer: number) => call<void>("accept_offer", { offer });
export const refuseOffer = (offer: number) => call<void>("refuse_offer", { offer });
export const undoRelink = (id: number) => call<void>("undo_relink", { id });
/** Closes the followed line: every id up to this one. */
export const closeFollowed = (upTo: number) => call<void>("close_followed", { upTo });
/** Where the events are in another library folder; "library-check" reports { done, total } meanwhile. */
export const checkLibrary = (path: string) => call<LibraryCheck>("check_library", { path });
/** After save_settings: relinks the events found elsewhere; how many. */
export const relinkLibrary = (path: string) => call<number>("relink_library", { path });
/** "Remove from Pickadee": the event leaves every list; its photos, decisions and files stay. */
export const removeEvent = (event: number) => call<void>("remove_event", { event });
/** Settings' "Bring back": a removed event shows again, as it was. */
export const bringBackEvent = (event: number) => call<void>("bring_back_event", { event });
/** The events removed from Pickadee, the latest removed first. */
export const removedEvents = () => call<RemovedEvent[]>("removed_events");
/** "Write to this folder": its card comes back. */
export const setEventWrites = (event: number, on: boolean) => call<EventCard>("set_event_writes", { event, on });
/** Renames the event, and the folder the app made with it; its card as it is then. */
export const renameEvent = (event: number, name: string) => call<EventCard>("rename_event", { event, name });
/** "Rescan folders": the event's folder is listed again (found and Pickadee's own events alike) and the
 * catalog follows it: photos moved into or out of a rejects folder keep their id and decisions. */
export const rescanEvent = (event: number) => call<RescanSummary>("rescan_event", { event });

// The life list.
export const lifeListSummary = () => call<LifeSummary>("life_list_summary");
// Hand-off: the DxO and Lightroom lists.
/** The lists, worked out now; the app sends them as the `handoff` event too (every 2 min, and on each read). */
export const handoffLists = () => call<HandoffLists>("handoff_lists");

/** The threatened species the catalog knows of: status by name in lower case. */
export const threatenedSpecies = () => call<Record<string, string>>("threatened_species");
/** Each photo's GPS position as [latitude, longitude], for those that have one. */
export const photoPlaces = (photos: number[]) => call<Record<number, [number, number]>>("photo_places", { photos });

// ----- Export to ---------------------------------------------------------------------------
/** Which file of a photo goes: its denoised version when it has one, or its own file. */
export type ExportVersion = "denoised" | "original";
/** A program photos can be exported to: found on this computer, or chosen by hand. */
export interface ExportProgram {
  id: string;
  name: string;
  /** Chosen by hand, not found by Windows. */
  chosen: boolean;
  /** On Pickadee's list of denoisers: it asks before it gets denoised versions. */
  denoiser: boolean;
  /** The user said Original for it. */
  original: boolean;
  /** The user chose a version for it. */
  decided: boolean;
  /** How many times photos were exported to it (the two used most are quick actions). */
  uses: number;
}
export interface ExportPrograms {
  programs: ExportProgram[];
  /** How many of the photos asked about have a denoised version. */
  denoised: number;
}
export interface ExportResult {
  /** Nothing was sent: ask which version goes, then export again with it. */
  asked: boolean;
  sent: number;
  /** Of those sent (or, when asked, of the photos), how many as their denoised version. */
  denoised: number;
  /** Photos one launch of the program didn't take. */
  left: number;
  /** The photos sent, kept now. */
  photos: PhotoSummary[];
}
/** The Export to list for `photos`. */
export const exportPrograms = (photos: number[]) => call<ExportPrograms>("export_programs", { photos });
/**
 * Exports `photos` to a program and keeps them, as one undoable action. `version` is the user's
 * choice just now (remembered for the program); null follows what is remembered.
 */
export const exportTo = (program: string, photos: number[], version: ExportVersion | null) =>
  call<ExportResult>("export_to", { program, photos, version });
/** "Choose a program…": Windows' file dialog; the program then stays in the list. Null when cancelled. */
export const exportChoose = () => call<ExportProgram | null>("export_choose");
/** The folder dialog for the files Pickadee writes out; null when cancelled. */
export const exportFolder = () => call<string | null>("export_folder");
/** The event's birds as a CSV in eBird's Record Format, written into `folder`. */
export const exportEbird = (event: number, folder: string) =>
  call<{ species: number; leftOut: number; file: string }>("export_ebird", { event, folder });
/** `photos` as JPEGs cropped around their animal into `folder`; those written are kept. */
export const exportCrops = (photos: number[], folder: string) =>
  call<{ written: number; noAnimal: number; failed: string[]; photos: PhotoSummary[] }>("export_crops", { photos, folder });
/** The photos' files selected in Explorer, one window per folder. */
export const showInFolder = (photos: number[]) => call<void>("show_in_folder", { photos });
export const lifeListPage = (query: DexQuery) => call<DexPage>("life_list_page", { query });
/** One species by its key (`DexRow.key`); null when neither seen nor in the guide. `scope` ("world",
 * "none" or a country code) picks its guide's look-alikes. */
export const lifeListEntry = (key: string, scope: string) => call<DexDetail | null>("life_list_entry", { key, scope });
/** The packs of "world" or a country code. */
export const lifeListPacks = (scope: string) => call<DexPack[]>("life_list_packs", { scope });
/** One pack's cards; null when the scope hasn't got it. */
export const lifeListPack = (scope: string, id: string) => call<DexPackCards | null>("life_list_pack", { scope, id });
/** What Wikipedia says about a species, by its scientific name: kept in the catalog, fetched once
 * (again after 180 days); `refresh` asks again. */
export const speciesAbout = (scientific: string, refresh = false) => call<About>("species_about", { scientific, refresh });
/** Opens an article of a note (English, French or Chinese Wikipedia) in the default browser. */
export const openWikipedia = (url: string) => call<void>("open_wikipedia", { url });
/** Subscribes to an app event; returns an unsubscribe function. */
export async function on<T>(
  event:
    | "cards"
    | "usb-cameras"
    | "import-progress"
    | "models-status"
    | "import-done"
    | "import-queue"
    | "card-scan"
    | "card-clear"
    | "engine"
    | "engine-status"
    | "event-read"
    | "nas-scan"
    | "suggestions"
    | "open-photo"
    | "storage-status"
    | "handoff"
    | "update-status"
    | "library-check",
  handler: (payload: T) => void,
): Promise<() => void> {
  if (!inApp) return mock.on(event, handler as (p: unknown) => void);
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(event, (e) => handler(e.payload));
}

/** The generation of the pictures the host caches under a photo's or clip's id, in their URLs: the
 * webview keeps them a day, and those from before ids were unique may be another photo's. */
export const CACHED = "g=2";
/** Image URLs. In mock mode they point at generated placeholders. */
export const previewUrl = (id: number) => (inApp ? `http://pickadee.localhost/preview/${id}` : mock.imageUrl(id));
/** The eye inset: 320 px of the full-size picture at 1:1 with `at` (fractions) at its centre; the mark, else the measured eye, else the middle when `at` is null. */
export const eyeUrl = (id: number, at: [number, number] | null) =>
  inApp
    ? `http://pickadee.localhost/eye/${id}?${at ? `at=${at.map((v) => v.toFixed(4)).join(",")}&` : ""}${CACHED}`
    : mock.eyeUrl(id, at);
export const thumbUrl = (id: number) => (inApp ? `http://pickadee.localhost/thumb/${id}?${CACHED}` : mock.imageUrl(id));
/** The thumbnail of a photo still on a card, made from the card when it is asked for. */
export const cardThumbUrl = (scan: number, index: number) => (inApp ? `http://pickadee.localhost/card/${scan}/${index}` : mock.imageUrl(index));
/** The life list's 480 px square around the photo's animal, upright. */
export const portraitUrl = (id: number) => (inApp ? `http://pickadee.localhost/portrait/${id}?${CACHED}` : mock.portraitUrl(id));
/** A clip's original or proxy, and its thumbnail (the pickadee protocol; a dev clip and placeholders in mock mode). */
export const videoUrl = (id: number, proxy: boolean) =>
  inApp ? `http://pickadee.localhost/${proxy ? "vproxy" : "video"}/${id}` : mock.videoUrl(id, proxy);
export const videoThumbUrl = (id: number) => (inApp ? `http://pickadee.localhost/vthumb/${id}?${CACHED}` : mock.imageUrl(9000 + id));
/** A frame the page took of a clip with no thumbnail, kept as its thumbnail, with the duration it read. */
export function postVideoFrame(id: number, jpeg: Blob, durationMs: number): Promise<void> {
  if (!inApp) return Promise.resolve();
  return fetch(`http://pickadee.localhost/vthumb/${id}?ms=${Math.round(durationMs)}`, { method: "POST", body: jpeg }).then(() => {});
}

/** The photo as a 2048 px JPEG, base64. */
export const shareJpeg = (photo: number): Promise<string> => call("share_jpeg", { photo });
/** Saves that JPEG to a folder the user picks: the file's name, null when cancelled. */
export const saveShareJpeg = (photo: number): Promise<string | null> => call("save_share_jpeg", { photo });
