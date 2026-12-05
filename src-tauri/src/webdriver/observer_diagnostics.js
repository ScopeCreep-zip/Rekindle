// WebDriver-test builds only (`webdriver::observer_diagnostics`): count the
// main-thread work that can spin without a native stack to show it. Each
// observer and frame callback is counted by the code location that created
// or requested it (script path and line, never page content), so a sample
// names the spinning path.
(() => {
  const counts = { resize: 0, mutation: 0, frames: 0, focus: 0, scroll: 0, longTasks: 0 };
  let longTasksSupported = false;
  const sites = new Map();

  // The first stack frame in a page script: "dir/file.ext:line". This
  // script runs from no URL, so its own frames never match.
  const siteOf = (stack) => {
    for (const line of (stack ?? "").split("\n")) {
      const at = /((?:https?|tauri|ipc|asset|file):\/\/[^\s)]+?):(\d+):\d+/.exec(line);
      if (!at) continue;
      const path = at[1]
        .replace(/[?#].*$/, "")
        .split("/")
        .slice(-2)
        .join("/");
      return `${path.slice(-72)}:${at[2]}`;
    }
    return "unknown";
  };
  const tally = (kind, site) => {
    counts[kind]++;
    const key = `${kind} ${site}`;
    sites.set(key, (sites.get(key) ?? 0) + 1);
  };

  if (typeof ResizeObserver === "function") {
    window.ResizeObserver = class extends ResizeObserver {
      constructor(callback) {
        const site = siteOf(new Error().stack);
        super((entries, observer) => {
          tally("resize", site);
          callback.call(observer, entries, observer);
        });
      }
    };
  }
  if (typeof MutationObserver === "function") {
    window.MutationObserver = class extends MutationObserver {
      constructor(callback) {
        const site = siteOf(new Error().stack);
        super((records, observer) => {
          tally("mutation", site);
          callback.call(observer, records, observer);
        });
      }
    };
  }
  const frame = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) => {
    const site = siteOf(new Error().stack);
    return frame((time) => {
      tally("frames", site);
      callback(time);
    });
  };
  document.addEventListener("focusin", () => counts.focus++, true);
  document.addEventListener("scroll", () => counts.scroll++, true);
  if (window.PerformanceObserver?.supportedEntryTypes?.includes("longtask")) {
    try {
      new PerformanceObserver((list) => {
        counts.longTasks += list.getEntries().filter((entry) => entry.duration > 50).length;
      }).observe({ type: "longtask" });
      longTasksSupported = true;
    } catch {
      // This WebView cannot observe long tasks: the sample says so (null).
    }
  }

  // One second's counts, then reset, with the five busiest callback sites.
  window.__rekindleObserverSample = () => {
    const sample = {
      ...counts,
      longTasks: longTasksSupported ? counts.longTasks : null,
      sites: [...sites]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 5)
        .map(([key, n]) => `${key} x${n}`),
    };
    for (const kind of Object.keys(counts)) counts[kind] = 0;
    sites.clear();
    return sample;
  };
})();
