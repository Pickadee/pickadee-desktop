<script lang="ts">
  // A guide's memory hook (plan species-guide): "Little egret wears golden slippers.", in the
  // accent, italic, after a small lightbulb.
  let { text }: { text: string } = $props();
</script>

<p class="gr">
  <svg class="gr-bulb" width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
    <path
      d="M12 3.2a6.1 6.1 0 0 0-3.7 11c.8.6 1.2 1.4 1.2 2.3v.6h5v-.6c0-.9.4-1.7 1.2-2.3a6.1 6.1 0 0 0-3.7-11Z"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-linejoin="round"
    ></path>
    <path d="M9.8 19.6h4.4M10.6 22h2.8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"></path>
  </svg>
  <span class="sr">To remember:</span>
  <span class="gr-text">{text}</span>
</p>

<style>
  .gr {
    /* The containing block of its screen-reader text (.sr is absolute). */
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 0;
    color: var(--accent);
  }
  .gr-bulb {
    flex: none;
    margin-top: 2px;
  }
  .gr-text {
    font-style: italic;
    font-size: 13.5px;
    line-height: 1.45;
  }
</style>
