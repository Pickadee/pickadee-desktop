<script lang="ts" module>
  let marks = 0;
</script>

<script lang="ts">
  // The app's mark: the red-whiskered bulbul's head in side profile on a tan tile (the
  // "Middle" drawing): crest, cheek, whisker and a shine in the eye, in the bird's own colours,
  // whatever the accent. The same drawing makes the app icons (src-tauri/icons/bulbul.svg).
  let { size = 22, label = "" }: { size?: number; label?: string } = $props();
  /** The tile's clip, one per mark on the page. */
  const clip = `bulbul-tile-${++marks}`;
</script>

<svg
  class="mark"
  width={size}
  height={size}
  viewBox="0 0 64 64"
  role={label ? "img" : undefined}
  aria-label={label || undefined}
  aria-hidden={label ? undefined : "true"}
>
  <defs><clipPath id={clip}><rect width="64" height="64" rx="15" /></clipPath></defs>
  <rect width="64" height="64" rx="15" fill="#dcc9ae" />
  <g clip-path="url(#{clip})">
    <path d="M-2 64C2 52 10 45 20 40.5L40 46 48 64Z" fill="#7b6151" />
    <path d="M43 43C46.5 50 48 57 47 64H29C29 56.5 31 50.5 34 46Z" fill="#fbf7ef" />
  </g>
  <path d="M46 30.8Q51.5 31 56 34.5 51 36 46.5 36.6Z" fill="#1f1815" stroke="#1f1815" stroke-width="1.4" stroke-linejoin="round" />
  <path
    d="M28 4.5C28.5 12 33.5 18.5 40.5 22.5 44.5 25 46.8 28.5 47 31.5 47.2 36.5 45.5 41 41.5 44 36 47.5 27 47 21.5 42 18 38.5 18 31.5 20 26.5 21.8 20 24 11 28 4.5Z"
    fill="#1f1815"
    stroke="#1f1815"
    stroke-width="1.8"
    stroke-linejoin="round"
  />
  <path d="M27 39.5C28.5 36 34 35.2 39.5 36 43 36.6 44.3 39 42.3 41.2 38.5 44.5 29.5 44.3 27 39.5Z" fill="#fbf7ef" />
  <path
    d="M28 33.6C31 32.2 34.6 33 36.4 35.6 33.6 37.6 30 37.6 27.6 36 27.2 35.1 27.4 34.2 28 33.6Z"
    fill="#e8463a"
    stroke="#e8463a"
    stroke-width=".8"
    stroke-linejoin="round"
  />
  <circle cx="39" cy="30.2" r="2.5" fill="#0b0807" stroke="#5b463b" stroke-width=".7" />
  <circle cx="39.9" cy="29.3" r=".95" fill="#fff" />
</svg>

<style>
  .mark {
    flex: none;
    display: block;
  }
</style>
