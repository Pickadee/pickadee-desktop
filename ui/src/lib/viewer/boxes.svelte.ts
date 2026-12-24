// The eye box and the animal's box on the photo: off unless the user switched them on (B, or the
// button on the photo), and remembered across photos, events and restarts.

const KEY = "pickadee.photoBoxes";

function readChoice(): boolean {
  try {
    return localStorage.getItem(KEY) === "on";
  } catch {
    return false;
  }
}

class PhotoBoxes {
  on = $state(readChoice());

  toggle() {
    this.on = !this.on;
    try {
      localStorage.setItem(KEY, this.on ? "on" : "off");
    } catch {
      /* storage unavailable */
    }
  }
}

export const photoBoxes = new PhotoBoxes();
