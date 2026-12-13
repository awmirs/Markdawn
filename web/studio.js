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
  const ttfLabelEl = document.getElementById("ttf-label");
  const btnSaveStyle = document.getElementById("btn-save-mdstyle");
  const ctlSyncScroll = document.getElementById("ctl-sync-scroll");
  const syncToggleLabel = document.getElementById("sync-scroll-label");
  const styleTabs = Array.prototype.slice.call(document.querySelectorAll(".style-tab[data-tab]"));
  const stylePanes = Array.prototype.slice.call(document.querySelectorAll(".style-tab-pane[data-tab-pane]"));

  function updateSyncScrollUi(enabled) {
    if (ctlSyncScroll) ctlSyncScroll.checked = !!enabled;
    if (syncToggleLabel) {
      syncToggleLabel.classList.toggle("is-active", !!enabled);
      syncToggleLabel.setAttribute("aria-pressed", enabled ? "true" : "false");
    }
  }

  function setActiveStyleTab(tabName) {
    styleTabs.forEach(function (tab) {
      const active = tab.getAttribute("data-tab") === tabName;
      tab.classList.toggle("is-active", active);
      tab.setAttribute("aria-selected", active ? "true" : "false");
    });
    stylePanes.forEach(function (pane) {
      const active = pane.getAttribute("data-tab-pane") === tabName;
      pane.classList.toggle("hidden", !active);
    });
  }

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

  // Bidirectional smooth scroll-sync state
  let syncScrollEnabled = ctlSyncScroll ? ctlSyncScroll.checked : true;
  let totalDocLines = 1;
  let lastEditorLine = null;
  let cachedAnchors = null;
  let cachedAnchorHeight = -1;
  let followRaf = 0;
  let followLastTime = 0;
  let followPos = 0;
  let followAppliedTop = 0;
  let followTargetY = null;
  let isProgrammaticScroll = false;
  let suppressPreviewEchoUntil = 0;
  let suppressEditorFollowUntil = 0;
  let scrollEditorTimer = null;
  let lastSentEditorAt = 0;
  let lastSentEditorLine = -1;
  let pendingEditorScrollLine = null;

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
      invalidateScrollAnchors();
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
    isProgrammaticScroll = true;
    previewEl.innerHTML = "";
    while (tmp.firstChild) {
      previewEl.appendChild(tmp.firstChild);
    }
    previewWrapEl.scrollTo(sx, sy);
    followAppliedTop = previewWrapEl.scrollTop;
    isProgrammaticScroll = false;
    invalidateScrollAnchors();
    if (syncScrollEnabled && followTargetY !== null && lastEditorLine !== null) {
      followTargetY = scrollTopForLine(lastEditorLine);
    }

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

  function prefersReducedMotion() {
    return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  }

  function invalidateScrollAnchors() {
    cachedAnchors = null;
    cachedAnchorHeight = -1;
  }

  function getScrollAnchors() {
    const h = previewEl.scrollHeight;
    if (cachedAnchors && cachedAnchorHeight === h) return cachedAnchors;
    const wrapRect = previewWrapEl.getBoundingClientRect();
    const baseScroll = previewWrapEl.scrollTop;
    const nodes = previewEl.querySelectorAll("[data-source-line]");
    const anchors = [];
    for (let i = 0; i < nodes.length; i++) {
      const el = nodes[i];
      // Prefer leaf source-line nodes so nested containers don't overlap child blocks/items
      if (el.querySelector("[data-source-line]")) continue;
      const sLine = parseInt(el.getAttribute("data-source-line") || "0", 10);
      if (!sLine || sLine < 1) continue;
      const eLineRaw = parseInt(el.getAttribute("data-source-end") || String(sLine), 10);
      const line = sLine - 1;
      const endLine = Math.max(line, (eLineRaw || sLine) - 1);
      const rect = el.getBoundingClientRect();
      const top = Math.max(0, rect.top - wrapRect.top + baseScroll);
      const bottom = Math.max(top, rect.bottom - wrapRect.top + baseScroll);
      anchors.push({ line, endLine, top, bottom });
    }
    anchors.sort(function (a, b) {
      return a.line - b.line || a.top - b.top;
    });
    cachedAnchors = anchors;
    cachedAnchorHeight = h;
    return anchors;
  }

  function contentYForLine(targetLine) {
    const anchors = getScrollAnchors();
    const docH = Math.max(previewEl.scrollHeight, previewWrapEl.scrollHeight);
    if (!anchors.length || targetLine <= 0) return 0;
    if (totalDocLines > 1 && targetLine >= totalDocLines - 1) return docH;
    let lo = 0;
    let hi = anchors.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (anchors[mid].line <= targetLine) lo = mid + 1;
      else hi = mid;
    }
    if (lo === 0) {
      const first = anchors[0];
      return first.line > 0 ? (targetLine / first.line) * first.top : 0;
    }
    const a = anchors[lo - 1];
    const b = anchors[lo];
    if (targetLine <= a.endLine) {
      const span = Math.max(1, a.endLine - a.line + 1);
      const frac = Math.min(1, Math.max(0, (targetLine - a.line) / span));
      return a.top + frac * (a.bottom - a.top);
    }
    if (b && b.line > a.endLine) {
      const gap = Math.max(1, b.line - a.endLine);
      const frac = Math.min(1, Math.max(0, (targetLine - a.endLine) / gap));
      return a.bottom + frac * (b.top - a.bottom);
    }
    const remLines = Math.max(1, (totalDocLines - 1) - a.endLine);
    const frac = Math.min(1, Math.max(0, (targetLine - a.endLine) / remLines));
    return a.bottom + frac * Math.max(0, docH - a.bottom);
  }

  function lineForContentY(y) {
    const anchors = getScrollAnchors();
    const docH = Math.max(previewEl.scrollHeight, previewWrapEl.scrollHeight);
    const maxLine = Math.max(0, totalDocLines - 1);
    if (!anchors.length || y <= 0) return 0;
    if (y >= docH) return maxLine;
    let lo = 0;
    let hi = anchors.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (anchors[mid].top <= y) lo = mid + 1;
      else hi = mid;
    }
    if (lo === 0) {
      const first = anchors[0];
      return first.top > 0 ? Math.max(0, (y / first.top) * first.line) : 0;
    }
    const a = anchors[lo - 1];
    const b = anchors[lo];
    if (y <= a.bottom) {
      const h = Math.max(1, a.bottom - a.top);
      const frac = Math.min(1, Math.max(0, (y - a.top) / h));
      return a.line + frac * Math.max(0, a.endLine - a.line + 1);
    }
    if (b && b.top > a.bottom) {
      const h = Math.max(1, b.top - a.bottom);
      const frac = Math.min(1, Math.max(0, (y - a.bottom) / h));
      return a.endLine + frac * Math.max(1, b.line - a.endLine);
    }
    const tailH = Math.max(1, docH - a.bottom);
    const frac = Math.min(1, Math.max(0, (y - a.bottom) / tailH));
    return Math.min(maxLine, a.endLine + frac * Math.max(0, maxLine - a.endLine));
  }

  function scrollTopForLine(targetLine) {
    const maxScroll = Math.max(0, previewWrapEl.scrollHeight - previewWrapEl.clientHeight);
    if (maxScroll <= 0 || targetLine <= 0) return 0;
    if (totalDocLines > 1 && targetLine >= totalDocLines - 1) return maxScroll;
    const y = contentYForLine(targetLine);
    return Math.min(maxScroll, Math.max(0, y - previewWrapEl.clientHeight * 0.5));
  }

  function focalLineFromPreviewScroll() {
    const st = previewWrapEl.scrollTop;
    const ch = previewWrapEl.clientHeight;
    const maxScroll = Math.max(0, previewWrapEl.scrollHeight - ch);
    const maxLine = Math.max(0, totalDocLines - 1);
    if (maxScroll <= 0 || st <= 1) return 0;
    if (st >= maxScroll - 2) return maxLine;
    const edgeRamp = Math.min(28, maxScroll * 0.15);
    let focalY;
    if (st < edgeRamp && edgeRamp > 0) {
      focalY = (st / edgeRamp) * (st + ch * 0.5);
    } else if (maxScroll - st < edgeRamp && edgeRamp > 0) {
      const t = (maxScroll - st) / edgeRamp;
      const centerY = st + ch * 0.5;
      const bottomY = previewWrapEl.scrollHeight;
      focalY = bottomY - t * (bottomY - centerY);
    } else {
      focalY = st + ch * 0.5;
    }
    return Math.min(maxLine, Math.max(0, Math.round(lineForContentY(focalY))));
  }

  function stopFollowAnimation() {
    if (followRaf) {
      cancelAnimationFrame(followRaf);
      followRaf = 0;
    }
    followTargetY = null;
  }

  function stepFollowPreview(now) {
    followRaf = 0;
    if (!syncScrollEnabled || followTargetY === null) return;
    if (Math.abs(previewWrapEl.scrollTop - followAppliedTop) > 2) {
      followTargetY = null;
      return;
    }
    const dest = followTargetY;
    const dt = Math.max(0, Math.min(now - followLastTime, 64));
    followLastTime = now;
    followPos += (dest - followPos) * (1 - Math.exp(-dt / 42));
    isProgrammaticScroll = true;
    suppressPreviewEchoUntil = performance.now() + 220;
    if (Math.abs(followPos - dest) < 0.75 || prefersReducedMotion()) {
      previewWrapEl.scrollTop = dest;
      followAppliedTop = previewWrapEl.scrollTop;
      isProgrammaticScroll = false;
      followTargetY = null;
      return;
    }
    previewWrapEl.scrollTop = followPos;
    followAppliedTop = previewWrapEl.scrollTop;
    isProgrammaticScroll = false;
    followRaf = requestAnimationFrame(stepFollowPreview);
  }

  function followEditorLine(line, immediate) {
    lastEditorLine = line;
    if (!syncScrollEnabled) return;
    if (performance.now() < suppressEditorFollowUntil) return;
    const dest = scrollTopForLine(line);
    if (Math.abs(previewWrapEl.scrollTop - dest) < 1.5 && !followRaf) return;
    if (immediate || prefersReducedMotion()) {
      stopFollowAnimation();
      isProgrammaticScroll = true;
      suppressPreviewEchoUntil = performance.now() + 220;
      previewWrapEl.scrollTop = dest;
      followAppliedTop = previewWrapEl.scrollTop;
      isProgrammaticScroll = false;
      return;
    }
    followTargetY = dest;
    if (!followRaf) {
      followPos = previewWrapEl.scrollTop;
      followAppliedTop = followPos;
      followLastTime = performance.now();
      followRaf = requestAnimationFrame(stepFollowPreview);
    }
  }

  function flushEditorScroll() {
    scrollEditorTimer = null;
    if (!syncScrollEnabled || pendingEditorScrollLine === null) return;
    const line = pendingEditorScrollLine;
    pendingEditorScrollLine = null;
    if (line === lastSentEditorLine) return;
    lastSentEditorLine = line;
    lastSentEditorAt = performance.now();
    if (window.openidea && window.openidea.editor && typeof window.openidea.editor.scrollTo === "function") {
      window.openidea.editor.scrollTo(line);
    } else {
      postToPlugin({ kind: "scroll_editor", line: line });
    }
  }

  function scheduleEditorScroll(line) {
    if (!syncScrollEnabled) return;
    pendingEditorScrollLine = line;
    const now = performance.now();
    const elapsed = now - lastSentEditorAt;
    if (elapsed >= 65 && !scrollEditorTimer) {
      flushEditorScroll();
    } else if (!scrollEditorTimer) {
      scrollEditorTimer = setTimeout(flushEditorScroll, Math.max(16, 65 - elapsed));
    }
  }

  previewWrapEl.addEventListener("wheel", stopFollowAnimation, { passive: true });
  previewWrapEl.addEventListener("touchstart", stopFollowAnimation, { passive: true });
  previewWrapEl.addEventListener("pointerdown", stopFollowAnimation, { passive: true });
  previewWrapEl.addEventListener(
    "scroll",
    function () {
      if (!syncScrollEnabled) return;
      if (isProgrammaticScroll) return;
      if (performance.now() < suppressPreviewEchoUntil && Math.abs(previewWrapEl.scrollTop - followAppliedTop) <= 2) {
        return;
      }
      stopFollowAnimation();
      suppressEditorFollowUntil = performance.now() + 260;
      scheduleEditorScroll(focalLineFromPreviewScroll());
    },
    { passive: true }
  );

  updateSyncScrollUi(syncScrollEnabled);

  if (ctlSyncScroll) {
    ctlSyncScroll.addEventListener("change", function () {
      syncScrollEnabled = ctlSyncScroll.checked;
      updateSyncScrollUi(syncScrollEnabled);
      postToPlugin({ kind: "set_sync_scroll", enabled: syncScrollEnabled });
      if (!syncScrollEnabled) {
        stopFollowAnimation();
        if (scrollEditorTimer) {
          clearTimeout(scrollEditorTimer);
          scrollEditorTimer = null;
        }
        pendingEditorScrollLine = null;
      } else {
        lastSentEditorLine = -1;
        if (lastEditorLine !== null) followEditorLine(lastEditorLine, false);
      }
    });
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

  function tomlStr(val) {
    return (
      '"' +
      String(val || "")
        .replace(/\\/g, "\\\\")
        .replace(/"/g, '\\"')
        .replace(/\r/g, "\\r")
        .replace(/\n/g, "\\n")
        .replace(/\t/g, "\\t") +
      '"'
    );
  }

  function buildMdStyleToml() {
    const rawCss = String(ctl.customCss.value || "");
    const cssToml = rawCss.indexOf('"""') === -1 ? `"""\n${rawCss}\n"""` : tomlStr(rawCss);
    return [
      `preset = ${tomlStr(ctl.preset.value)}`,
      `custom_css = ${cssToml}`,
      "",
      "[page]",
      `size = ${tomlStr(ctl.pageSize.value)}`,
      `orientation = ${tomlStr(ctl.orientation.value)}`,
      `margins = ${tomlStr(ctl.margins.value)}`,
      "",
      "[typography]",
      `font_size = ${tomlStr(ctl.fontSizePt.value + "pt")}`,
      `line_height = ${ctl.lineHeight.value}`,
      `toc = ${ctl.toc.checked}`,
      `number_headings = ${ctl.numberHeadings.checked}`,
      `cover_page = ${ctl.coverPage.checked}`,
      `code_line_numbers = ${ctl.codeLineNumbers.checked}`,
      "",
      "[header]",
      `left = ${tomlStr(ctl.headerLeft.value)}`,
      `right = ${tomlStr(ctl.headerRight.value)}`,
      "",
      "[footer]",
      `left = ${tomlStr(ctl.footerLeft.value)}`,
      `right = ${tomlStr(ctl.footerRight.value)}`,
      "",
      "[export]",
      `dpi = ${ctl.dpi.value}`,
      `jpg_quality = ${ctl.jpgQuality.value}`,
      `png_continuous = ${ctl.pngContinuous.checked}`,
      `watermark = ${tomlStr(ctl.watermark.value)}`,
      "",
      "[diagram]",
      `theme = ${tomlStr(ctl.diagramTheme.value)}`,
      `look = ${tomlStr(ctl.diagramLook.value)}`,
      `curve = ${tomlStr(ctl.diagramCurve.value)}`,
      `spacing = ${tomlStr(ctl.diagramSpacing.value)}`,
      `transparent_bg = ${ctl.diagramBackground.value === "transparent"}`,
      "",
    ].join("\n");
  }

  btnStyle.addEventListener("click", function () {
    const isHidden = stylePanel.classList.toggle("hidden");
    const expanded = !isHidden;
    btnStyle.classList.toggle("is-active", expanded);
    btnStyle.setAttribute("aria-expanded", expanded ? "true" : "false");
  });

  styleTabs.forEach(function (tab, idx) {
    tab.addEventListener("click", function () {
      const target = tab.getAttribute("data-tab");
      if (target) setActiveStyleTab(target);
    });
    tab.addEventListener("keydown", function (ev) {
      if (ev.key !== "ArrowLeft" && ev.key !== "ArrowRight") return;
      ev.preventDefault();
      const nextIdx = (idx + (ev.key === "ArrowRight" ? 1 : -1) + styleTabs.length) % styleTabs.length;
      const nextTab = styleTabs[nextIdx];
      if (nextTab) {
        const target = nextTab.getAttribute("data-tab");
        if (target) setActiveStyleTab(target);
        nextTab.focus();
      }
    });
  });

  Object.values(ctl).forEach(function (el) {
    if (!el || el === ctl.format) return;
    el.addEventListener("change", requestPreview);
  });

  btnSync.addEventListener("click", function () {
    btnSync.classList.remove("is-spinning");
    void btnSync.offsetWidth;
    btnSync.classList.add("is-spinning");
    setTimeout(function () {
      btnSync.classList.remove("is-spinning");
    }, 450);
    requestPreview();
  });

  btnExport.addEventListener("click", function () {
    statsEl.classList.remove("is-error");
    statsEl.classList.add("is-busy");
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
    const fontName = f.name || "custom.ttf";
    postToPlugin({
      kind: "load_font",
      name: fontName,
      base64: btoa(bin),
    });
    if (ttfLabelEl) ttfLabelEl.textContent = fontName;
    btnLoadTtf.classList.add("has-font");
    btnLoadTtf.title = "Custom font loaded: " + fontName + " (click to replace)";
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
          if (msg.docName) {
            docNameEl.textContent = msg.docName;
            docNameEl.title = msg.docName;
          }
          if (typeof msg.lineCount === "number" && msg.lineCount > 0) {
            totalDocLines = msg.lineCount;
          }
          const nextCss = msg.css || "";
          if (nextCss !== lastCss) {
            lastCss = nextCss;
            styleTag.textContent = nextCss;
          }
          renderPreviewWithSvgCache(msg.html || "");
          statsEl.classList.remove("is-busy", "is-error");
          if (msg.stats) statsEl.textContent = msg.stats;
        } else if (msg.kind === "sync_scroll_state") {
          syncScrollEnabled = !!msg.enabled;
          updateSyncScrollUi(syncScrollEnabled);
          if (!syncScrollEnabled) stopFollowAnimation();
        } else if (msg.kind === "editor_scroll") {
          if (typeof msg.line === "number") {
            followEditorLine(msg.line, false);
          }
        } else if (msg.kind === "export_ready") {
          statsEl.classList.remove("is-busy", "is-error");
          statsEl.textContent = "Exported";
          const data = msg.encoding === "utf8" ? msg.data : base64ToBytes(msg.data);
          await window.openidea.saveFile({
            name: msg.filename,
            data: data,
          });
        } else if (msg.kind === "error") {
          statsEl.classList.remove("is-busy");
          statsEl.classList.add("is-error");
          statsEl.textContent = "Error";
        }
      });
    }

    if (window.openidea.editor && typeof window.openidea.editor.onViewport === "function") {
      window.openidea.editor.onViewport(function (vp) {
        if (vp && typeof vp.firstLine === "number") {
          if (typeof vp.lineCount === "number" && vp.lineCount > 0) totalDocLines = vp.lineCount;
          const midLine = typeof vp.lastLine === "number" ? (vp.firstLine + vp.lastLine) * 0.5 : vp.firstLine;
          followEditorLine(midLine, false);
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
          docNameEl.title = currentDoc.name;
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
