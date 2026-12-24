// The download's progress (index.html, #progress). Trunk calls this while it
// loads the game's .wasm: `current` is what has arrived, counted after the
// browser has unpacked it, `total` the size of the file (web/wasm-size.sh).
export default function () {
  const bar = document.getElementById("progress");
  return {
    onStart: () => (bar.hidden = false),
    onProgress: ({ current, total }) => (bar.value = current / total),
    onComplete: () => (bar.hidden = true),
    // Trunk drops the error when there is an initializer. A panic has already
    // written its own message (mc-app/src/web.rs).
    onFailure: (reason) => {
      console.error(reason);
      const error = document.getElementById("error");
      if (error.textContent) return;
      document.getElementById("status").textContent = "";
      error.textContent = `The game could not be loaded. Reload the page to try again.\n\n${reason}`;
    },
  };
}
