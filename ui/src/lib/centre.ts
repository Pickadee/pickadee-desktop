/** Puts a row of Cull's column (a burst, a clip) in the middle of its list. Room is left past the
 * first and the last row only when this one needs it to be in the middle. */
export function centre(row: HTMLElement) {
  const list = row.parentElement;
  if (!list) return;
  const first = list.firstElementChild as HTMLElement;
  const last = list.lastElementChild as HTMLElement;
  // Both measured before either is set: the padding over the list moves every row.
  const middle = row.offsetTop + row.offsetHeight / 2;
  const above = middle - first.offsetTop;
  const below = last.offsetTop + last.offsetHeight - middle;
  list.style.paddingTop = `${Math.max(5, list.clientHeight / 2 - above)}px`;
  list.style.paddingBottom = `${Math.max(8, list.clientHeight / 2 - below)}px`;
  row.scrollIntoView({ block: "center" });
}
