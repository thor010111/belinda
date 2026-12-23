// A small model of Belinda's strip: src/strip.rs has the real one.
(() => {
  const stage = document.getElementById("stage");
  const display = stage.querySelector(".display");
  const GAP = 8, PRESETS = [1 / 3, 1 / 2, 2 / 3];
  const NAMES = ["Terminal", "Safari", "Mail", "Notes", "Xcode", "Calendar", "Music", "Finder"];
  let made = 0, scroll = 0, c = 1, columns = [];

  const open = () => {
    const el = document.createElement("button");
    el.className = "win";
    el.tabIndex = -1;
    el.textContent = NAMES[made % NAMES.length];
    el.style.background = `var(--w${(made % 4) + 1})`;
    made++;
    stage.append(el);
    const win = { el };
    el.addEventListener("click", () => {
      c = columns.findIndex((col) => col.rows.includes(win));
      columns[c].r = columns[c].rows.indexOf(win);
      draw();
    });
    return { f: 0.5, r: 0, rows: [win] };
  };

  const draw = () => {
    const W = display.clientWidth - 2 * GAP, H = display.clientHeight - 2 * GAP;
    const left = display.offsetLeft - display.offsetWidth / 2 + GAP, top = display.offsetTop + GAP;
    let x = 0;
    const spans = columns.map((col) => {
      const w = (col.full ? 1 : col.f) * (W + GAP) - GAP, at = x;
      x += w + GAP;
      return [at, w];
    });
    const total = x - GAP;
    if (total <= W) scroll = (total - W) / 2;
    else {
      const [at, w] = spans[c];
      if (at < scroll) scroll = at;
      if (at + w > scroll + W) scroll = at + w - W;
      scroll = Math.max(0, Math.min(scroll, total - W));
    }
    columns.forEach((col, i) => {
      const [at, w] = spans[i], h = (H - GAP * (col.rows.length - 1)) / col.rows.length;
      col.rows.forEach(({ el }, r) => {
        el.style.width = `${w}px`;
        el.style.height = `${h}px`;
        el.style.transform = `translate(${left + at - scroll}px, ${top + r * (h + GAP)}px)`;
        el.classList.toggle("on", i === c && r === col.r);
        el.classList.toggle("out", at + w <= scroll + 1 || at >= scroll + W - 1);
      });
    });
  };

  const step = (d) => { c = Math.max(0, Math.min(columns.length - 1, c + d)); };
  const actions = {
    left: () => step(-1),
    right: () => step(1),
    up: () => { const col = columns[c]; col.r = Math.max(0, col.r - 1); },
    down: () => { const col = columns[c]; col.r = Math.min(col.rows.length - 1, col.r + 1); },
    move: (d) => {
      const to = c + d;
      if (!columns[to]) return;
      [columns[c], columns[to]] = [columns[to], columns[c]];
      c = to;
    },
    moveLeft: () => actions.move(-1),
    moveRight: () => actions.move(1),
    width: () => {
      const col = columns[c], now = col.full ? 1 : col.f;
      col.full = false;
      col.f = PRESETS.find((p) => p > now + 0.005) ?? PRESETS[0];
    },
    maximize: () => { columns[c].full = !columns[c].full; },
    stack: () => {
      const col = columns[c];
      if (col.rows.length > 1) {
        const [win] = col.rows.splice(col.r, 1);
        col.r = Math.min(col.r, col.rows.length - 1);
        columns.splice(c, 0, { f: col.f, r: 0, rows: [win] });
      } else if (c > 0) {
        columns.splice(c, 1);
        c--;
        columns[c].rows.push(col.rows[0]);
        columns[c].r = columns[c].rows.length - 1;
      }
    },
    open: () => {
      if (columns.reduce((n, col) => n + col.rows.length, 0) >= 12) return;
      columns.splice(++c, 0, open());
    },
  };
  const run = (name) => { actions[name](); draw(); };

  document.querySelectorAll("[data-do]").forEach((b) => b.addEventListener("click", () => run(b.dataset.do)));
  stage.addEventListener("keydown", (e) => {
    if (e.metaKey || (e.ctrlKey && !e.altKey)) return;
    const name = {
      ArrowLeft: e.shiftKey ? "moveLeft" : "left", ArrowRight: e.shiftKey ? "moveRight" : "right",
      ArrowUp: "up", ArrowDown: "down", KeyR: "width", KeyF: "maximize", Comma: "stack",
    }[e.code];
    if (!name) return;
    e.preventDefault();
    run(name);
  });

  columns = [open(), open(), open(), open()];
  columns[0].f = columns[2].f = PRESETS[0];
  draw();
  new ResizeObserver(draw).observe(stage);

  // Action list filter
  const filter = document.getElementById("filter"), rows = [...document.querySelectorAll("#action-list tbody tr")];
  const none = document.getElementById("no-match");
  filter.addEventListener("input", () => {
    const words = filter.value.toLowerCase().split(/\s+/).filter(Boolean);
    rows.forEach((row) => { row.hidden = !words.every((w) => row.textContent.toLowerCase().includes(w)); });
    none.hidden = rows.some((row) => !row.hidden);
  });
})();
