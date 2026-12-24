// When the user leaves an event (training spec 5.3): Desktop then asks Pickadee Training to
// retrain if photos of it were decided by hand since the last training.

export type Screen = "home" | "lifelist" | "search" | "cull" | "viewer";

/** The screens that show one event, one of the open events. */
export const EVENT_SCREENS: Screen[] = ["cull"];

/** Where the window is: a screen, and the event it shows. */
export interface Place {
  screen: Screen;
  event: number | null;
}

/** The event left by going from `from` to `to`: `from` showed an event and `to` shows another, or
 * none. Null when no event was left. */
export function leftEvent(from: Place, to: Place): number | null {
  if (!EVENT_SCREENS.includes(from.screen) || from.event === null) return null;
  const stays = EVENT_SCREENS.includes(to.screen) && to.event === from.event;
  return stays ? null : from.event;
}
