// The sidebar's list of open events can be collapsed, and it stays so across restarts.

const KEY = "pickadee.sideEventsCollapsed";

function readChoice(): boolean {
  try {
    return localStorage.getItem(KEY) === "on";
  } catch {
    return false;
  }
}

class SideEvents {
  collapsed = $state(readChoice());

  toggle() {
    this.collapsed = !this.collapsed;
    try {
      localStorage.setItem(KEY, this.collapsed ? "on" : "off");
    } catch {
      /* storage unavailable */
    }
  }
}

export const sideEvents = new SideEvents();
