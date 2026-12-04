"use strict";
(() => {
  const divider = id("pane-divider"),
    workspace = id("workspace");
  const saved = loadLocal("cameraShare", 0.56);
  let ratio = Number.isFinite(saved) ? saved : 0.56;
  let tracking = null;
  function bounds() {
    const style = getComputedStyle(workspace);
    const left =
      workspace.getBoundingClientRect().left + parseFloat(style.paddingLeft);
    const width =
      workspace.clientWidth -
      parseFloat(style.paddingLeft) -
      parseFloat(style.paddingRight) -
      divider.offsetWidth;
    const minimum = Math.min(300 / Math.max(1, width), 0.45);
    return { left, width, minimum };
  }
  function render() {
    if (!divider.offsetWidth) return;
    const { minimum } = bounds();
    const value = Math.max(minimum, Math.min(1 - minimum, ratio));
    workspace.style.setProperty("--page-width", value + "fr");
    workspace.style.setProperty("--chat-width", 1 - value + "fr");
    divider.setAttribute("aria-valuemin", Math.round(minimum * 100));
    divider.setAttribute("aria-valuemax", Math.round((1 - minimum) * 100));
    divider.setAttribute("aria-valuenow", Math.round(value * 100));
  }
  function set(value) {
    const { minimum } = bounds();
    ratio = Math.max(minimum, Math.min(1 - minimum, value));
    render();
  }
  function move(event) {
    if (event.pointerId !== tracking) return;
    const { left, width } = bounds();
    set((event.clientX - left - divider.offsetWidth / 2) / width);
  }
  divider.onpointerdown = (event) => {
    if (tracking !== null || event.button !== 0) return;
    event.preventDefault();
    divider.focus({ preventScroll: true });
    tracking = event.pointerId;
    workspace.classList.add("resizing");
    divider.setPointerCapture(tracking);
  };
  function finish() {
    if (tracking === null) return;
    const pointer = tracking;
    tracking = null;
    if (divider.hasPointerCapture(pointer))
      divider.releasePointerCapture(pointer);
    workspace.classList.remove("resizing");
    storeLocal("cameraShare", ratio);
  }
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", (event) => {
    if (event.pointerId === tracking) {
      move(event);
      finish();
    }
  });
  window.addEventListener("pointercancel", (event) => {
    if (event.pointerId === tracking) finish();
  });
  window.addEventListener("blur", finish);
  divider.ondblclick = () => {
    set(0.56);
    storeLocal("cameraShare", ratio);
  };
  divider.onkeydown = (event) => {
    const value = Number(divider.getAttribute("aria-valuenow")) / 100;
    const next = {
      ArrowLeft: value - 0.02,
      ArrowRight: value + 0.02,
      Home: 0,
      End: 1,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    set(next);
    storeLocal("cameraShare", ratio);
  };
  const observer = new ResizeObserver(render);
  observer.observe(workspace);
  observer.observe(divider);
})();
