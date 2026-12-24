<script lang="ts" module>
  // The marks an open event uses in several places: the title bar, the photo's corner, the
  // frames under it and the details. One drawing each, so the tick that filters the kept photos is
  // the tick over the kept frames. Their words are the tooltips and names of the buttons around them.
  const BOLD = 2.6;
  const ICONS = {
    all: ['<rect x="3.5" y="8" width="13" height="11" rx="2"/><path d="M7.5 5H18a2.5 2.5 0 0 1 2.5 2.5V15"/>'],
    kept: ['<path d="M5 12.5l4.5 4.5L19 7.5"/>', BOLD],
    rejected: ['<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>', BOLD],
    photo: ['<rect x="3.5" y="5" width="17" height="14" rx="2"/><path d="M3.5 16l5-5 4 4 2.5-2.5 5.5 5.5"/>'],
    grid: [
      '<rect x="3.5" y="3.5" width="7" height="7" rx="1.6"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.6"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.6"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.6"/>',
    ],
    videos: ['<rect x="3" y="6.5" width="12.5" height="11" rx="2"/><path d="M15.5 10.5l5.5-3v9l-5.5-3z"/>'],
    star: ['<path d="M12 3.6l2.55 5.2 5.75.84-4.16 4.05.98 5.72L12 16.7l-5.12 2.7.98-5.72L3.7 9.64l5.75-.84z"/>', 1.7],
    export: ['<path d="M13 4h7v7"/><path d="M20 4l-9 9"/><path d="M18 14.5V18a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h3.5"/>'],
    bursts: ['<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16M5.6 8.5h.8M5.6 12h.8M5.6 15.5h.8"/>'],
    frames: ['<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 15h18"/>'],
    details: ['<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M15 4v16"/>'],
    panels: ['<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16M9 15h12"/>'],
    caret: ['<path d="M6 9l6 6 6-6"/>', 2.2],
    eye: ['<path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6z"/><circle cx="12" cy="12" r="2.6"/>'],
    // Mark the eye: an eye with a plus, apart from the plain eye that says how sharp it is.
    markeye: [
      '<path d="M13 17.9c-.3 0-.7.1-1 .1-6 0-9.5-6-9.5-6S6 6 12 6s9.5 6 9.5 6-.4.7-1.2 1.6"/><circle cx="12" cy="12" r="2.9" fill="currentColor" stroke="none"/><path d="M18.5 15.5v6M15.5 18.5h6"/>',
    ],
    // The animal's corners (B): rounded corners round a small bird, as they are drawn on the photo.
    animal: [
      '<path d="M3 8V6.5A3.5 3.5 0 0 1 6.5 3H8M16 3h1.5A3.5 3.5 0 0 1 21 6.5V8M21 16v1.5a3.5 3.5 0 0 1-3.5 3.5H16M8 21H6.5A3.5 3.5 0 0 1 3 17.5V16"/><path d="M7.5 14.8c2.6 0 3.2-1.3 3.7-3.2.4-1.7 1.4-2.6 2.7-2.6 1.2 0 2 .8 2.1 1.9l1.5.9-1.6.5c-.2 2.7-2 4.2-4.6 4.2-1.5 0-2.7-.6-3.8-1.7z" fill="currentColor" stroke="none"/>',
    ],
    // Full screen as arrows: four corners would look like the animal's.
    full: ['<path d="M14 4h6v6M20 4l-7 7M10 20H4v-6M4 20l7-7"/>'],
    unfull: ['<path d="M20 4l-6 6M14 5v5h5M4 20l6-6M10 19v-5H5"/>'],
    // The panels' own hide and show buttons: the way the panel goes.
    left: ['<path d="M12 6l-6 6 6 6M18 6l-6 6 6 6"/>'],
    right: ['<path d="M6 6l6 6-6 6M12 6l6 6-6 6"/>'],
    down: ['<path d="M6 6l6 6 6-6M6 12l6 6 6-6"/>'],
    up: ['<path d="M6 12l6-6 6 6M6 18l6-6 6 6"/>'],
    keyboard: ['<rect x="2.5" y="6" width="19" height="12.5" rx="2.5"/><path d="M6.5 10h.01M10.2 10h.01M13.9 10h.01M17.5 10h.01M8 14.5h8"/>'],
    close: ['<path d="M6 6l12 12M18 6L6 18"/>', 2],
    inset: ['<rect x="3" y="5" width="18" height="14" rx="2"/><rect x="12.5" y="11.5" width="6" height="5" rx="1" fill="currentColor"/>'],
    subject: ['<path d="M4 8V5.5A1.5 1.5 0 0 1 5.5 4H8M16 4h2.5A1.5 1.5 0 0 1 20 5.5V8M20 16v2.5a1.5 1.5 0 0 1-1.5 1.5H16M8 20H5.5A1.5 1.5 0 0 1 4 18.5V16"/><circle cx="12" cy="12" r="3"/>'],
    undo: ['<path d="M8 5L4 9l4 4"/><path d="M4 9h10a5.5 5.5 0 0 1 0 11h-3"/>'],
    pencil: ['<path d="M4 20l1-4.5L16.5 4a2 2 0 0 1 2.9 0l.6.6a2 2 0 0 1 0 2.9L8.5 19 4 20z"/><path d="M14.5 6l3.5 3.5"/>'],
    folder: ['<path d="M3.5 7.5V18a1.5 1.5 0 0 0 1.5 1.5h14a1.5 1.5 0 0 0 1.5-1.5V9.5A1.5 1.5 0 0 0 19 8h-7l-2-2.5H5A1.5 1.5 0 0 0 3.5 7z"/>'],
    rescan: ['<path d="M19.5 12a7.5 7.5 0 0 1-13.1 5"/><path d="M4.5 12a7.5 7.5 0 0 1 13.1-5"/><path d="M18 3.5v3.8h-3.8"/><path d="M6 20.5v-3.8h3.8"/>'],
    remove: ['<path d="M3 12s3.3-6 9-6c1.6 0 3 .5 4.2 1.2M21 12s-3.3 6-9 6c-1.6 0-3-.5-4.2-1.2"/><path d="M4 4l16 16"/>'],
  } satisfies Record<string, [string, number?]>;
  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  let { name, size = 16 }: { name: IconName; size?: number } = $props();
  const icon = $derived(ICONS[name] as [string, number?]);
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={icon[1] ?? 1.8}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  style:flex="none"
  style:display="block">{@html icon[0]}</svg
>
