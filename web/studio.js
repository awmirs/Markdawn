(function () {
  const docNameEl = document.getElementById("doc-name");
  const statsEl = document.getElementById("doc-stats");
  const previewEl = document.getElementById("preview");
  const stylePanel = document.getElementById("style-panel");
  const btnSync = document.getElementById("btn-sync");
  const btnStyle = document.getElementById("btn-style");
  const btnExport = document.getElementById("btn-export");
  let hasBoundDocument = false;
  const btnLoadTtf = document.getElementById("btn-load-ttf");
  const btnSaveStyle = document.getElementById("btn-save-mdstyle");

  const ctl = {
    preset: document.getElementById("ctl-preset"),
    format: document.getElementById("ctl-format"),
    pageSize: document.getElementById("ctl-page-size"),
    orientation: document.getElementById("ctl-orientation"),
    margins: document.getElementById("ctl-margins"),
    fontSizePt: document.getElementById("ctl-font-size"),
    lineHeight: document.getElementById("ctl-line-height"),
    dpi: document.getElementById("ctl-dpi"),
    jpgQuality: document.getElementById("ctl-jpg-quality"),
    watermark: document.getElementById("ctl-watermark"),
    toc: document.getElementById("ctl-toc"),
    numberHeadings: document.getElementById("ctl-num-headings"),
    coverPage: document.getElementById("ctl-cover"),
    codeLineNumbers: document.getElementById("ctl-linenos"),
    pngContinuous: document.getElementById("ctl-png-cont"),
    headerLeft: document.getElementById("ctl-h-left"),
    headerRight: document.getElementById("ctl-h-right"),
    footerLeft: document.getElementById("ctl-f-left"),
    footerRight: document.getElementById("ctl-f-right"),
    customCss: document.getElementById("ctl-custom-css"),
  };

  let styleTag = document.getElementById("markdawn-live-css");
  if (!styleTag) {
    styleTag = document.createElement("style");
    styleTag.id = "markdawn-live-css";
    document.head.appendChild(styleTag);
  }

  let currentDoc = { name: "document.md", text: "" };

  function gatherOverrides() {
    return {
      preset: ctl.preset.value,
      pageSize: ctl.pageSize.value,
      orientation: ctl.orientation.value,
      margins: ctl.margins.value,
      fontSizePt: ctl.fontSizePt.value,
      lineHeight: ctl.lineHeight.value,
      dpi: ctl.dpi.value,
      jpgQuality: ctl.jpgQuality.value,
      watermark: ctl.watermark.value,
      toc: String(ctl.toc.checked),
      numberHeadings: String(ctl.numberHeadings.checked),
      coverPage: String(ctl.coverPage.checked),
      codeLineNumbers: String(ctl.codeLineNumbers.checked),
      pngContinuous: String(ctl.pngContinuous.checked),
      headerLeft: ctl.headerLeft.value,
      headerRight: ctl.headerRight.value,
      footerLeft: ctl.footerLeft.value,
      footerRight: ctl.footerRight.value,
      customCss: ctl.customCss.value,
    };
  }

  function postToPlugin(payload) {
    if (window.openidea && typeof window.openidea.postMessage === "function") {
      window.openidea.postMessage(JSON.stringify(payload));
    }
  }

  function requestPreview() {
    const payload = {
      kind: "render_preview",
      overrides: gatherOverrides(),
    };
    if (hasBoundDocument) {
      payload.name = currentDoc.name;
      payload.text = currentDoc.text;
    }
    postToPlugin(payload);
  }

  function base64ToBytes(b64) {
    const bin = atob(b64);
    const arr = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      arr[i] = bin.charCodeAt(i);
    }
    return arr;
  }

  function buildMdStyleToml() {
    return [
      `preset = "${ctl.preset.value}"`,
      `custom_css = """\n${ctl.customCss.value}\n"""`,
      "",
      "[page]",
      `size = "${ctl.pageSize.value}"`,
      `orientation = "${ctl.orientation.value}"`,
      `margins = "${ctl.margins.value}"`,
      "",
      "[typography]",
      `font_size = "${ctl.fontSizePt.value}pt"`,
      `line_height = ${ctl.lineHeight.value}`,
      `toc = ${ctl.toc.checked}`,
      `number_headings = ${ctl.numberHeadings.checked}`,
      `cover_page = ${ctl.coverPage.checked}`,
      `code_line_numbers = ${ctl.codeLineNumbers.checked}`,
      "",
      "[header]",
      `left = "${ctl.headerLeft.value}"`,
      `right = "${ctl.headerRight.value}"`,
      "",
      "[footer]",
      `left = "${ctl.footerLeft.value}"`,
      `right = "${ctl.footerRight.value}"`,
      "",
      "[export]",
      `dpi = ${ctl.dpi.value}`,
      `jpg_quality = ${ctl.jpgQuality.value}`,
      `png_continuous = ${ctl.pngContinuous.checked}`,
      `watermark = "${ctl.watermark.value}"`,
      "",
    ].join("\n");
  }

  btnStyle.addEventListener("click", function () {
    stylePanel.classList.toggle("hidden");
  });

  Object.values(ctl).forEach(function (el) {
    if (!el || el === ctl.format) return;
    el.addEventListener("change", requestPreview);
  });

  btnSync.addEventListener("click", requestPreview);

  btnExport.addEventListener("click", function () {
    statsEl.textContent = "Exporting…";
    const payload = {
      kind: "export",
      format: ctl.format.value,
      overrides: gatherOverrides(),
    };
    if (hasBoundDocument) {
      payload.name = currentDoc.name;
      payload.text = currentDoc.text;
    }
    postToPlugin(payload);
  });

  btnSaveStyle.addEventListener("click", async function () {
    if (window.openidea && window.openidea.saveFile) {
      await window.openidea.saveFile({
        name: ".mdstyle.toml",
        data: buildMdStyleToml(),
      });
    }
  });

  btnLoadTtf.addEventListener("click", async function () {
    if (!window.openidea || !window.openidea.openFile) return;
    const files = await window.openidea.openFile({
      filters: [{ name: "TrueType Fonts", extensions: ["ttf"] }],
    });
    if (!files || !files.length) return;
    const f = files[0];
    const bytes = f.data instanceof Uint8Array ? f.data : new Uint8Array(await f.arrayBuffer());
    let bin = "";
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
      bin += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
    }
    postToPlugin({
      kind: "load_font",
      name: f.name || "custom.ttf",
      base64: btoa(bin),
    });
  });

  async function init() {
    if (!window.openidea) return;

    if (typeof window.openidea.onMessage === "function") {
      window.openidea.onMessage(async function (raw) {
        let msg;
        try {
          msg = typeof raw === "string" ? JSON.parse(raw) : raw;
        } catch (_) {
          return;
        }
        if (msg.kind === "preview") {
          const sx = window.scrollX;
          const sy = window.scrollY;
          if (msg.docName) docNameEl.textContent = msg.docName;
          styleTag.textContent = msg.css || "";
          previewEl.innerHTML = msg.html || "";
          if (msg.stats) statsEl.textContent = msg.stats;
          window.scrollTo(sx, sy);
        } else if (msg.kind === "export_ready") {
          statsEl.textContent = "Air-Gapped";
          const data = msg.encoding === "utf8" ? msg.data : base64ToBytes(msg.data);
          await window.openidea.saveFile({
            name: msg.filename,
            data: data,
          });
        } else if (msg.kind === "error") {
          statsEl.textContent = "Error";
        }
      });
    }

    if (window.openidea.document && typeof window.openidea.document.get === "function") {
      try {
        const doc = await window.openidea.document.get();
        if (doc && typeof doc.text === "string") {
          hasBoundDocument = true;
          currentDoc = { name: doc.name || "document.md", text: doc.text };
          docNameEl.textContent = currentDoc.name;
          requestPreview();
        }
      } catch (_) {}
      if (typeof window.openidea.document.onChange === "function") {
        window.openidea.document.onChange(function (update) {
          if (update && typeof update.text === "string") {
            hasBoundDocument = true;
            currentDoc.text = update.text;
            requestPreview();
          }
        });
      }
    }

    postToPlugin({ kind: "ready" });
  }

  init();
})();
