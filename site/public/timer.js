const clock = document.querySelector("#clock");
const toggle = document.querySelector("#toggle");
const reset = document.querySelector("#reset");
const notice = document.querySelector("#notice");
const row = document.querySelector(".current a");
const duration = 25 * 60 * 1000;
let remaining = duration;
let deadline = 0;
let interval;

function render() {
  const seconds = Math.ceil(remaining / 1000);
  const minutes = String(Math.floor(seconds / 60)).padStart(2, "0");
  const time = `${minutes}:${String(seconds % 60).padStart(2, "0")}`;
  if (clock.textContent !== time) {
    clock.replaceChildren(
      ...Array.from(time, (char) => {
        if (char === ":") return char;
        const digit = document.createElement("span");
        digit.textContent = char;
        return digit;
      }),
    );
    row.textContent = time;
    row.setAttribute("aria-label", `${time} — return to the focus timer`);
  }
  toggle.firstElementChild.textContent = deadline ? "Ⅱ" : "▶";
  toggle.lastElementChild.textContent = deadline
    ? "Pause"
    : remaining && remaining < duration
      ? "Resume"
      : "Start focus";
  reset.hidden = !deadline && remaining === duration;
  notice.textContent = remaining ? "" : "Session complete. Time for a break.";
}

function stop() {
  clearInterval(interval);
  deadline = 0;
  render();
}

function tick() {
  remaining = Math.max(0, deadline - Date.now());
  if (!remaining) stop();
  else render();
}

toggle.onclick = (event) => {
  if (deadline) {
    remaining = Math.max(0, deadline - Date.now());
    stop();
  } else {
    const reveal =
      reset.hidden && event.detail && !matchMedia("(prefers-reduced-motion: reduce)").matches;
    remaining ||= duration;
    deadline = Date.now() + remaining;
    interval = setInterval(tick, 1000);
    render();
    if (reveal) {
      reset.animate(
        [
          { opacity: 0, transform: "translateX(-6px) scale(.94)" },
          { opacity: 1, transform: "none" },
        ],
        { duration: 160, easing: "ease-out" },
      );
    }
  }
};

reset.onclick = () => {
  remaining = duration;
  toggle.focus();
  stop();
};

clock.textContent = "";
render();
document.querySelector(".controls").hidden = false;
