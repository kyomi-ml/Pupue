import navigate from "../assets/sounds/navigate.wav";
import toggle from "../assets/sounds/toggle.wav";
import complete from "../assets/sounds/complete.wav";
import connect from "../assets/sounds/connect.wav";
import disconnect from "../assets/sounds/disconnect.wav";
import tap from "../assets/sounds/tap.wav";

const files = { navigate, toggle, complete, connect, disconnect, tap };
let active,
  last = -Infinity;
export function play(name, volume = 50) {
  if (
    !files[name] ||
    performance.now() - last < 75 ||
    !volume ||
    document.hidden
  )
    return;
  last = performance.now();
  active?.pause();
  active = new Audio(files[name]);
  active.volume = Math.min(1, Math.max(0, volume / 100));
  active.play().catch(() => {});
}
