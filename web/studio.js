(function () {
  const docNameEl = document.getElementById("doc-name");
  const statsEl = document.getElementById("doc-stats");
  const previewWrapEl = document.getElementById("preview-wrap");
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
    diagramTheme: document.getElementById("ctl-diagram-theme"),
    diagramLook: document.getElementById("ctl-diagram-look"),
    diagramCurve: document.getElementById("ctl-diagram-curve"),
    diagramSpacing: document.getElementById("ctl-diagram-spacing"),
    diagramBackground: document.getElementById("ctl-diagram-bg"),
  };

  let styleTag = document.getElementById("markdawn-live-css");
  if (!styleTag) {
    styleTag = document.createElement("style");
    styleTag.id = "markdawn-live-css";
    document.head.appendChild(styleTag);
  }

  let currentDoc = { name: "document.md", text: "" };
  let lastCss = "";
  let changeTimer = null;
  let resizeTimer = null;
  let renderSeq = 0;
  const svgCanvasCache = new Map();

  function schedulePreview(delayMs) {
    if (changeTimer) clearTimeout(changeTimer);
    changeTimer = setTimeout(function () {
      changeTimer = null;
      requestPreview();
    }, delayMs);
  }

  window.addEventListener("resize", function () {
    if (!previewWrapEl.classList.contains("is-resizing")) {
      previewWrapEl.classList.add("is-resizing");
    }
    if (resizeTimer) clearTimeout(resizeTimer);
    resizeTimer = setTimeout(function () {
      resizeTimer = null;
      previewWrapEl.classList.remove("is-resizing");
    }, 180);
  });

  function svgDimensions(svg) {
    const vb = svg.getAttribute("viewBox");
    let vbw = 0;
    let vbh = 0;
    if (vb) {
      const parts = vb.trim().split(/[\s,]+/);
      if (parts.length >= 4) {
        vbw = parseFloat(parts[2]) || 0;
        vbh = parseFloat(parts[3]) || 0;
      }
    }
    const wa = svg.getAttribute("width") || "";
    const ha = svg.getAttribute("height") || "";
    const w = !wa.endsWith("%") && parseFloat(wa) > 0 ? parseFloat(wa) : vbw || 300;
    const h = !ha.endsWith("%") && parseFloat(ha) > 0 ? parseFloat(ha) : vbh || 150;
    return { w, h };
  }

  function makeSvgCanvas(cached, isDirectSvg) {
    const c = document.createElement("canvas");
    c.width = cached.canvas.width;
    c.height = cached.canvas.height;
    c.style.width = cached.w + "px";
    c.style.height = "auto";
    if (isDirectSvg) c.className = "md-svg-bmp";
    const ctx = c.getContext("2d");
    if (ctx) ctx.drawImage(cached.canvas, 0, 0);
    return c;
  }

  function cachePut(key, val) {
    if (svgCanvasCache.size >= 48) {
      const oldest = svgCanvasCache.keys().next().value;
      if (oldest !== undefined) svgCanvasCache.delete(oldest);
    }
    svgCanvasCache.set(key, val);
  }

  let pumpScheduled = false;
  let activeQueue = [];
  let svgObserver = null;

  function renderOneJob(job) {
    if (job.seq !== renderSeq || !job.placeholder.isConnected) {
      return Promise.resolve();
    }
    const cached = svgCanvasCache.get(job.cacheKey);
    if (cached) {
      const c = job.placeholder;
      c.width = cached.canvas.width;
      c.height = cached.canvas.height;
      c.classList.remove("md-diagram-pending");
      const ctx = c.getContext("2d");
      if (ctx) ctx.drawImage(cached.canvas, 0, 0);
      return Promise.resolve();
    }

    return new Promise(function (resolve) {
      const clone = job.svg.cloneNode(true);
      clone.setAttribute("xmlns", "http://www.w3.org/2000/svg");
      clone.setAttribute("width", String(job.dims.w));
      clone.setAttribute("height", String(job.dims.h));

      const st = document.createElementNS("http://www.w3.org/2000/svg", "style");
      st.textContent =
        "svg{color:" + job.fgCol + ";}text{font-family:" + job.bodyFont + ";}text.m{font-family:ui-monospace,monospace;}";
      clone.insertBefore(st, clone.firstChild);

      const xml = new XMLSerializer().serializeToString(clone);
      const img = new Image();

      function finishPaint() {
        const dpr = Math.min(Math.max(window.devicePixelRatio || 1, 1.25), 1.5);
        const maxEdge = Math.max(job.dims.w, job.dims.h, 1);
        const s = Math.min(dpr, 1400 / maxEdge);
        const cw = Math.max(1, Math.round(job.dims.w * s));
        const ch = Math.max(1, Math.round(job.dims.h * s));
        const off = document.createElement("canvas");
        off.width = cw;
        off.height = ch;
        const octx = off.getContext("2d");
        if (octx) octx.drawImage(img, 0, 0, cw, ch);
        const entry = { canvas: off, w: job.dims.w, h: job.dims.h };
        cachePut(job.cacheKey, entry);
        if (job.seq === renderSeq && job.placeholder.isConnected) {
          const c = job.placeholder;
          c.width = cw;
          c.height = ch;
          c.classList.remove("md-diagram-pending");
          const pctx = c.getContext("2d");
          if (pctx) pctx.drawImage(off, 0, 0);
        }
        resolve();
      }

      img.onload = function () {
        if (typeof img.decode === "function") {
          img.decode().then(finishPaint, finishPaint);
        } else {
          finishPaint();
        }
      };
      img.onerror = function () {
        if (job.seq === renderSeq && job.placeholder.isConnected) {
          job.placeholder.replaceWith(job.svg);
        }
        resolve();
      };
      img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(xml);
    });
  }

  function schedulePump() {
    if (pumpScheduled || activeQueue.length === 0) return;
    pumpScheduled = true;
    requestAnimationFrame(function () {
      setTimeout(function () {
        pumpScheduled = false;
        const job = activeQueue.shift();
        if (!job) return;
        renderOneJob(job).then(function () {
          if (activeQueue.length > 0) schedulePump();
        });
      }, 16);
    });
  }

  function renderPreviewWithSvgCache(html) {
    const seq = ++renderSeq;
    activeQueue = [];
    if (svgObserver) {
      svgObserver.disconnect();
      svgObserver = null;
    }

    const tmp = document.createElement("div");
    tmp.innerHTML = html || "";

    const cs = getComputedStyle(previewEl);
    const fgCol = (cs.color || "#1f2328").replace(/[<>&]/g, "");
    const bodyFont = (cs.fontFamily || "sans-serif").replace(/"/g, "'").replace(/[<>&]/g, "");
    const styleKey = fgCol + "|" + bodyFont;

    const pendingJobs = [];
    const svgs = tmp.querySelectorAll(".md-diagram > svg, .markdawn-doc > svg");
    svgs.forEach(function (svg) {
      const isDirect = !svg.parentElement || !svg.parentElement.classList.contains("md-diagram");
      const rawXml = svg.outerHTML;
      const cacheKey = styleKey + "|" + rawXml;
      const hit = svgCanvasCache.get(cacheKey);
      if (hit) {
        svg.replaceWith(makeSvgCanvas(hit, isDirect));
      } else {
        const dims = svgDimensions(svg);
        const ph = document.createElement("canvas");
        ph.width = 1;
        ph.height = 1;
        ph.style.width = dims.w + "px";
        ph.style.height = "auto";
        ph.style.aspectRatio = dims.w + " / " + dims.h;
        ph.className = isDirect ? "md-svg-bmp md-diagram-pending" : "md-diagram-pending";
        svg.replaceWith(ph);
        pendingJobs.push({
          seq,
          svg,
          placeholder: ph,
          dims,
          cacheKey,
          fgCol,
          bodyFont,
          queued: false,
        });
      }
    });

    const sx = previewWrapEl.scrollLeft;
    const sy = previewWrapEl.scrollTop;
    previewEl.innerHTML = "";
    while (tmp.firstChild) {
      previewEl.appendChild(tmp.firstChild);
    }
    previewWrapEl.scrollTo(sx, sy);

    if (!pendingJobs.length) return;

    if (typeof IntersectionObserver === "function") {
      const byEl = new Map();
      pendingJobs.forEach(function (job) {
        byEl.set(job.placeholder, job);
      });
      svgObserver = new IntersectionObserver(
        function (entries) {
          entries.forEach(function (entry) {
            if (!entry.isIntersecting) return;
            const job = byEl.get(entry.target);
            if (!job || job.queued || job.seq !== renderSeq) return;
            job.queued = true;
            activeQueue.push(job);
            if (svgObserver) svgObserver.unobserve(entry.target);
          });
          schedulePump();
        },
        { root: previewWrapEl, rootMargin: "350px 0px" }
      );
      pendingJobs.forEach(function (job) {
        svgObserver.observe(job.placeholder);
      });
    } else {
      pendingJobs.forEach(function (job) {
        job.queued = true;
        activeQueue.push(job);
      });
      schedulePump();
    }
  }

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
      diagramTheme: ctl.diagramTheme.value,
      diagramLook: ctl.diagramLook.value,
      diagramCurve: ctl.diagramCurve.value,
      diagramSpacing: ctl.diagramSpacing.value,
      diagramBackground: ctl.diagramBackground.value,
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
      "[diagram]",
      `theme = "${ctl.diagramTheme.value}"`,
      `look = "${ctl.diagramLook.value}"`,
      `curve = "${ctl.diagramCurve.value}"`,
      `transparent_bg = ${ctl.diagramBackground.value === "transparent"}`,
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
          if (msg.docName) docNameEl.textContent = msg.docName;
          const nextCss = msg.css || "";
          if (nextCss !== lastCss) {
            lastCss = nextCss;
            styleTag.textContent = nextCss;
          }
          renderPreviewWithSvgCache(msg.html || "");
          if (msg.stats) statsEl.textContent = msg.stats;
        } else if (msg.kind === "export_ready") {
          statsEl.textContent = "Exported";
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
            schedulePreview(160);
          }
        });
      }
    }

    postToPlugin({
      kind: "ready",
      skipPreview: hasBoundDocument,
      overrides: gatherOverrides(),
    });
    setTimeout(function () {
      postToPlugin({ kind: "index_files" });
    }, 2500);
  }

  init();
})();
