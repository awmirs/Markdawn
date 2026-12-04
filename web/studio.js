(function () {
  const docNameEl = document.getElementById("doc-name");
  const previewEl = document.getElementById("preview");

  async function init() {
    if (!window.openidea || !window.openidea.document) {
      return;
    }

    const doc = await window.openidea.document.get();
    if (doc) {
      docNameEl.textContent = doc.name || "Markdown";
      previewEl.textContent = doc.text;
    }

    window.openidea.document.onChange(function (update) {
      previewEl.textContent = update.text;
    });
  }

  init();
})();
