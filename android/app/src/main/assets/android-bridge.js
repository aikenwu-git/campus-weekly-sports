/* Android WebView native bridge & Material 3 interactions (Campus Weekly Sports) */
(function () {
  if (!window.AndroidBridge) return;

  function lockPageScroll(lock) {
    document.documentElement.classList.toggle("modal-locked", lock);
    document.body.classList.toggle("modal-locked", lock);
  }

  // Wrap open/close modals to lock background scroll cleanly
  const origOpenSettings = window.openSettings;
  const origCloseSettings = window.closeSettings;
  const origOpenExport = window.openExportModal;
  const origCloseExport = window.closeExportModal;

  window.openSettings = function () {
    lockPageScroll(true);
    if (typeof origOpenSettings === "function") origOpenSettings();
  };
  window.closeSettings = function () {
    if (typeof origCloseSettings === "function") origCloseSettings();
    const eb = document.getElementById("exportBackdrop");
    if (!eb || !eb.classList.contains("open")) lockPageScroll(false);
  };
  window.openExportModal = async function () {
    lockPageScroll(true);
    if (typeof origOpenExport === "function") await origOpenExport();
  };
  window.closeExportModal = function () {
    if (typeof origCloseExport === "function") origCloseExport();
    const sb = document.getElementById("settingsBackdrop");
    if (!sb || !sb.classList.contains("open")) lockPageScroll(false);
  };

  // 1. Reliable Android native plain-text clipboard copy
  window.copyBroadcastText = async function () {
    if (typeof sportsData === "undefined" || !sportsData || !(sportsData.broadcast_lines || []).length) {
      if (typeof showToast === "function") showToast("过去一周暂无可复制的活跃赛果文案");
      return;
    }
    const text = sportsData.broadcast_lines.join("\n");
    const ok = window.AndroidBridge.copyText(text);
    if (typeof showToast === "function") {
      showToast(ok ? `已复制 ${sportsData.broadcast_lines.length} 条纯文本播报文案` : "复制失败");
    }
  };

  function formatLocalDate() {
    const d = new Date();
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, "0");
    const day = String(d.getDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  }

  // 2. Native Android Downloads/CampusWeeklySports JSON export
  window.exportJson = function () {
    if (typeof sportsData === "undefined" || !sportsData) {
      if (typeof showToast === "function") showToast("请先获取赛事数据");
      return;
    }
    const fname = `sports_weekly_data_${formatLocalDate()}.json`;
    const res = window.AndroidBridge.saveJsonFile(fname, JSON.stringify(sportsData, null, 2));
    if (typeof showToast === "function") {
      showToast(res.startsWith("ERROR:") ? res.slice(6) : `已保存至 ${res}`);
    }
  };

  // 3. Native Android landscape immersive fullscreen broadcast mode
  window.enterFullscreen = function () {
    window.AndroidBridge.toggleBroadcastFullscreen();
  };

  // 4. DOM hooks for touchmove scrim guard, fullscreen exit pill, and video play/share buttons
  window.addEventListener("DOMContentLoaded", function () {
    ["settingsBackdrop", "exportBackdrop"].forEach(function (id) {
      const bd = document.getElementById(id);
      if (bd) {
        bd.addEventListener("touchmove", function (e) {
          if (!e.target.closest(".modal")) {
            e.preventDefault();
          }
        }, { passive: false });
      }
    });

    if (!document.getElementById("androidFsExitBtn")) {
      const exitBtn = document.createElement("button");
      exitBtn.id = "androidFsExitBtn";
      exitBtn.textContent = "退出全屏";
      exitBtn.onclick = function () {
        window.AndroidBridge.toggleBroadcastFullscreen();
      };
      document.body.appendChild(exitBtn);
    }

    const locateBtn = document.getElementById("exportLocateBtn");
    if (locateBtn) {
      locateBtn.textContent = "🎬 播放成片";
      locateBtn.onclick = function () {
        window.AndroidBridge.openLastVideo();
      };
      if (!document.getElementById("androidShareVideoBtn")) {
        const shareBtn = document.createElement("button");
        shareBtn.id = "androidShareVideoBtn";
        shareBtn.className = "btn btn-sm";
        shareBtn.textContent = "📤 分享视频";
        shareBtn.style.display = "none";
        shareBtn.onclick = function () {
          window.AndroidBridge.shareLastVideo();
        };
        locateBtn.parentNode.insertBefore(shareBtn, locateBtn.nextSibling);

        const obs = new MutationObserver(function () {
          shareBtn.style.display = locateBtn.style.display;
        });
        obs.observe(locateBtn, { attributes: true, attributeFilter: ["style"] });
      }
    }

    // With our new 30x GPU shader renderer, 60fps exports in seconds!
    if (typeof selectExportFps === "function") {
      selectExportFps(60);
    }
  });
})();
