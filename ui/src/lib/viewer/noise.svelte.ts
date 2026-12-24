// Noise reduction in the raw viewer (see pipeline.ts): on unless the user switched it off (N in
// Cull, kept in localStorage), so a high-ISO raw can be judged without its grain and colour
// speckle; off shows the sensor's pixels as they are, to compare.

const KEY = "pickadee.noiseReduction";

function readChoice(): boolean {
  try {
    return localStorage.getItem(KEY) !== "off";
  } catch {
    return true;
  }
}

class NoiseReduction {
  on = $state(readChoice());

  toggle() {
    this.on = !this.on;
    try {
      localStorage.setItem(KEY, this.on ? "on" : "off");
    } catch {
      /* storage unavailable: the choice lasts this session */
    }
  }
}

export const noiseReduction = new NoiseReduction();
