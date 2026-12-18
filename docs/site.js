(() => {
  /**
   * 傳檔速度設定（集中管理）
   * TODO: 收到實測數據後，更新下列 MB/s 數值並將 isMeasured 改為 true。
   * 目前預設為典型家用／辦公室環境的保守參考估算值（並非實測宣告）。
   */
  const BENCHMARKS = {
    isMeasured: false,
    measuredNoteZh: '實測環境：請於此填入（例如 Mac 接 1G 有線 → iPhone Wi-Fi 6）',
    measuredNoteEn: 'Measured setup: fill in here (e.g. Mac 1G LAN → iPhone Wi-Fi 6)',
    homedrop: {
      wifi5: 45,  // Wi-Fi 5 (5 GHz) MB/s
      wifi6: 85,  // Wi-Fi 6 MB/s
      lan: 110,   // 有線 Gigabit LAN MB/s
    },
    cloudFast: {
      up: 10,     // 約 100 Mbps 上傳（實際 ~10 MB/s）
      down: 30,   // 約 300 Mbps 下載（實際 ~30 MB/s）
    },
    cloudSlow: {
      up: 4,      // 約 40 Mbps 上傳（實際 ~4 MB/s）
      down: 10,   // 約 100 Mbps 下載（實際 ~10 MB/s）
    },
  };

  const isEn = (document.documentElement.lang || '').toLowerCase().startsWith('en');

  const formatTime = (seconds) => {
    if (seconds < 1) return isEn ? '< 1 sec' : '不到 1 秒';
    const s = Math.round(seconds);
    if (s < 60) return isEn ? `${s} sec` : `${s} 秒`;
    const m = Math.floor(s / 60);
    const rem = s % 60;
    if (m < 60) {
      if (rem === 0) return isEn ? `${m} min` : `${m} 分鐘`;
      return isEn ? `${m} min ${rem} sec` : `${m} 分 ${rem} 秒`;
    }
    const h = Math.floor(m / 60);
    const rm = m % 60;
    if (rm === 0) return isEn ? `${h} hr` : `${h} 小時`;
    return isEn ? `${h} hr ${rm} min` : `${h} 小時 ${rm} 分`;
  };

  const formatSize = (mb) => {
    if (mb >= 1024) {
      const gb = mb / 1024;
      const text = Number.isInteger(gb) ? gb : gb.toFixed(1).replace(/\.0$/, '');
      return `${text} GB`;
    }
    return `${mb} MB`;
  };

  // --- 互動式傳檔時間試算 ---
  const est = document.getElementById('estimator');
  if (est) {
    let sizeMB = 2048; // 預設 2 GB（約 500 張高畫質照片）
    let net = 'wifi6';

    const presetBtns = Array.from(est.querySelectorAll('[data-size]'));
    const netBtns = Array.from(est.querySelectorAll('[data-net]'));
    const slider = document.getElementById('size-slider');
    const sliderVal = document.getElementById('size-val');
    const badge = document.getElementById('est-badge');
    const footnote = document.getElementById('est-footnote');
    const summary = document.getElementById('est-summary');

    const elHdSpeed = document.getElementById('hd-speed');
    const elHdTime = document.getElementById('hd-time');
    const elHdBar = document.getElementById('hd-bar');
    const elCfTime = document.getElementById('cf-time');
    const elCfBar = document.getElementById('cf-bar');
    const elCsTime = document.getElementById('cs-time');
    const elCsBar = document.getElementById('cs-bar');

    if (badge) {
      if (BENCHMARKS.isMeasured) {
        badge.classList.add('measured');
        badge.textContent = isEn ? 'Measured benchmark' : '實測數據';
      } else {
        badge.textContent = isEn
          ? 'Typical estimate · pending real benchmark'
          : '典型環境參考估算 · 待補實測數據';
      }
    }
    if (footnote && BENCHMARKS.isMeasured) {
      footnote.textContent = isEn ? BENCHMARKS.measuredNoteEn : BENCHMARKS.measuredNoteZh;
    }

    // 同步網路按鈕上顯示的 MB/s
    netBtns.forEach((btn) => {
      const key = btn.dataset.net;
      const spd = BENCHMARKS.homedrop[key];
      const tag = btn.querySelector('small');
      if (spd && tag) tag.textContent = `~${spd} MB/s`;
    });

    const render = () => {
      const hdSpeed = BENCHMARKS.homedrop[net] || BENCHMARKS.homedrop.wifi6;
      const hdSec = sizeMB / hdSpeed;
      const cfSec = sizeMB / BENCHMARKS.cloudFast.up + sizeMB / BENCHMARKS.cloudFast.down;
      const csSec = sizeMB / BENCHMARKS.cloudSlow.up + sizeMB / BENCHMARKS.cloudSlow.down;
      const maxSec = Math.max(hdSec, cfSec, csSec, 1);

      const pct = (sec) => `${Math.max(2, Math.min(100, (sec / maxSec) * 100)).toFixed(1)}%`;

      if (slider && Number(slider.value) !== sizeMB) slider.value = String(sizeMB);
      if (sliderVal) sliderVal.textContent = formatSize(sizeMB);

      if (elHdSpeed) elHdSpeed.textContent = `~${hdSpeed} MB/s`;
      if (elHdTime) elHdTime.textContent = formatTime(hdSec);
      if (elHdBar) elHdBar.style.width = pct(hdSec);

      if (elCfTime) elCfTime.textContent = formatTime(cfSec);
      if (elCfBar) elCfBar.style.width = pct(cfSec);

      if (elCsTime) elCsTime.textContent = formatTime(csSec);
      if (elCsBar) elCsBar.style.width = pct(csSec);

      const ratioFast = Math.max(1, Math.round(cfSec / hdSec));
      const ratioSlow = Math.max(1, Math.round(csSec / hdSec));
      if (summary) {
        if (isEn) {
          summary.textContent = `At ${formatSize(sizeMB)}, HomeDrop finishes in about ${formatTime(hdSec)} — roughly ${ratioFast}× to ${ratioSlow}× faster than a cloud upload + download round-trip, with zero internet bandwidth used.`;
        } else {
          summary.textContent = `傳送 ${formatSize(sizeMB)} 時，HomeDrop 約 ${formatTime(hdSec)} 完成；比透過雲端「上傳＋下載」來回快約 ${ratioFast}～${ratioSlow} 倍，而且完全不佔外網頻寬。`;
        }
      }
    };

    const syncPresetState = () => {
      presetBtns.forEach((b) => {
        b.setAttribute('aria-pressed', Number(b.dataset.size) === sizeMB ? 'true' : 'false');
      });
    };

    presetBtns.forEach((btn) => {
      btn.addEventListener('click', () => {
        sizeMB = Number(btn.dataset.size);
        syncPresetState();
        render();
      });
    });

    netBtns.forEach((btn) => {
      btn.addEventListener('click', () => {
        net = btn.dataset.net;
        netBtns.forEach((b) => b.setAttribute('aria-pressed', b === btn ? 'true' : 'false'));
        render();
      });
    });

    if (slider) {
      slider.addEventListener('input', () => {
        sizeMB = Number(slider.value);
        syncPresetState();
        render();
      });
    }

    syncPresetState();
    render();
  }

  // --- 通用分頁切換（比較表、截圖一覽） ---
  document.querySelectorAll('[data-tab-group]').forEach((group) => {
    const buttons = Array.from(group.querySelectorAll('[data-tab]'));
    const panels = Array.from(group.querySelectorAll('[data-panel]'));
    buttons.forEach((btn) => {
      btn.addEventListener('click', () => {
        const target = btn.dataset.tab;
        buttons.forEach((b) => b.setAttribute('aria-selected', b === btn ? 'true' : 'false'));
        panels.forEach((p) => {
          p.hidden = p.dataset.panel !== target;
        });
      });
    });
  });

  // --- 顯示最新版本號 ---
  const verEl = document.getElementById('ver');
  if (verEl) {
    fetch('https://api.github.com/repos/mic1491/homedrop/releases/latest')
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => {
        if (d && d.tag_name) {
          verEl.textContent = isEn
            ? `Latest ${d.tag_name} · Free download · Source available · No account required`
            : `最新版 ${d.tag_name}・免費下載・原始碼公開・不用註冊`;
        }
      })
      .catch(() => {});
  }
})();
