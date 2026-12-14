window.WN = (() => {
	const { icon } = FE;
	const clamp = (x, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, x));
	const smooth = (x) => x * x * (3 - 2 * x);
	const lerp = (a, b, x) => a + (b - a) * x;
	const span = (t, a, b) => clamp((t - a) / (b - a));
	const ramp = (t, a, b) => smooth(span(t, a, b));
	const mix = (a, b, x) =>
		Array.isArray(a) ? a.map((v, i) => lerp(v, b[i], x)) : lerp(a, b, x);
	const track = (t, frames) => {
		if (t <= frames[0][0]) return frames[0][1];
		for (let i = 0; i < frames.length - 1; i += 1) {
			const [t0, v0] = frames[i];
			const [t1, v1] = frames[i + 1];
			if (t < t1) return mix(v0, v1, ramp(t, t0, t1));
		}
		return frames[frames.length - 1][1];
	};
	const gate = (t, a, b, edge = 120) =>
		ramp(t, a, a + edge) * (1 - ramp(t, b - edge, b));
	const pulse = (t, a, hold) =>
		ramp(t, a, a + 60) * (1 - ramp(t, a + hold, a + hold + 120));
	const spring = (t, t0, from, to, w = 14, z = 0.6) => {
		const s = (t - t0) / 1000;
		if (s <= 0) return from;
		const wd = w * Math.sqrt(1 - z * z);
		const v =
			1 -
			Math.exp(-z * w * s) *
				(Math.cos(wd * s) + ((z * w) / wd) * Math.sin(wd * s));
		return mix(from, to, v);
	};

	const R = (x, y, w, h, bg, r = 0, extra = "") =>
		`<i class="sc-r" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;background:var(--${bg});border-radius:${r}px;${extra}"></i>`;
	const D = (key, cls, style, inner = "") =>
		`<div class="${cls}" data-k="${key}" style="${style}">${inner}</div>`;
	const cursor = (key) =>
		`<svg class="sc-ab sc-cur" data-k="${key}" style="left:0;top:0" viewBox="0 0 14 20" aria-hidden="true"><path d="M1 1 L1 16 L5 12.5 L8 19 L10.5 18 L7.5 11.5 L13 11.5 Z"/></svg>`;
	const at = (el, x, y) => {
		el.style.transform = `translate(${x}px,${y}px)`;
	};
	const show = (el, alpha) => {
		el.style.opacity = alpha;
	};

	const LANE = { x: 100, w: 840 };
	const lanePos = (t, loop) => (t / loop) * LANE.w;

	const frame = ({ canvas, panel, rows }) => {
		const ticks = Array.from({ length: 16 }, (_, i) =>
			R(LANE.x + i * 56, 8, 1, 6, "border-strong"),
		).join("");
		const lanes = rows
			.map(
				(row, i) =>
					`<div class="sc-ab sc-gut" style="left:0;top:${22 + i * 34}px">${icon(row.icon, "sm")}${R(30, 10, 36, 8, "neutral-7", 4)}</div><div class="sc-ab sc-lane ${row.dash ? "dash" : ""}" style="left:${LANE.x}px;top:${22 + i * 34}px;width:${LANE.w}px;overflow:hidden">${row.lane}</div>`,
			)
			.join("");
		return `<div class="sc-ab sc-bar">${D("logo", "sc-ab sc-logo", "")}${R(44, 14, 110, 8, "neutral-7", 4)}<div class="sc-ab sc-ibtn" style="left:792px;top:4px">${icon("undo-2", "sm")}</div><div class="sc-ab sc-ibtn" style="left:824px;top:4px">${icon("redo-2", "sm")}</div><div class="sc-ab sc-export" style="left:896px;top:5px">${icon("download", "sm")}</div></div><div class="sc-ab sc-canvas">${canvas}</div><div class="sc-ab sc-panel">${panel}</div><div class="sc-ab sc-tl">${ticks}${lanes}<div class="sc-ab sc-play" data-k="ph" style="left:${LANE.x}px"></div></div>`;
	};

	const picA = () =>
		[
			R(0, 0, 640, 360, "klein-2"),
			R(0, 0, 640, 28, "klein-3"),
			R(12, 10, 8, 8, "klein-8", 4),
			R(26, 10, 8, 8, "klein-6", 4),
			R(0, 28, 108, 332, "klein-1"),
			...[0, 1, 2, 3, 4, 5].map((i) =>
				R(14, 46 + i * 30, 80, 10, i === 1 ? "klein-8" : "klein-4", 5),
			),
			R(128, 48, 190, 16, "klein-9", 4),
			R(128, 74, 260, 8, "klein-4", 4),
			...[128, 292, 456].flatMap((x, i) => [
				R(x, 104, 152, 96, i === 2 ? "klein-4" : "klein-3", 8),
				R(x + 14, 118, 60, 8, "klein-6", 4),
				R(x + 14, 138, 110, 6, "klein-5", 3),
				R(x + 14, 152, 84, 6, "klein-5", 3),
			]),
			...[40, 70, 52, 92, 64, 100].map((h, i) =>
				R(128 + i * 32, 330 - h, 22, h, i % 2 ? "klein-8" : "klein-9", 4),
			),
			R(470, 236, 110, 110, "klein-5", 55),
			R(492, 258, 66, 66, "klein-3", 33),
		].join("");

	const picB = () =>
		[
			R(0, 0, 640, 360, "neutral-3"),
			R(0, 0, 640, 28, "neutral-4"),
			R(12, 10, 8, 8, "green-solid", 4),
			R(26, 10, 8, 8, "neutral-8", 4),
			R(532, 28, 108, 332, "neutral-2"),
			...[0, 1, 2, 3, 4].map((i) =>
				R(546, 46 + i * 30, 78, 10, i === 2 ? "green-solid" : "neutral-6", 5),
			),
			R(28, 48, 170, 16, "green-solid", 4),
			R(28, 74, 240, 8, "neutral-6", 4),
			R(28, 100, 480, 150, "neutral-4", 8),
			`<svg class="sc-ab" style="left:28px;top:100px" width="480" height="150" viewBox="0 0 480 150"><polyline points="16,120 70,96 124,108 178,60 232,78 286,36 340,52 394,24 464,40" fill="none" stroke="var(--green-solid)" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
			...[28, 196, 364].flatMap((x, i) => [
				R(x, 266, 144, 72, "neutral-4", 8),
				R(x + 14, 280, 50, 8, i === 1 ? "green-solid" : "neutral-8", 4),
				R(x + 14, 300, 100, 6, "neutral-6", 3),
				R(x + 14, 314, 70, 6, "neutral-6", 3),
			]),
		].join("");

	const slider = (key, y) =>
		`${R(12, y, 224, 4, "border", 2)}${D(`${key}f`, "sc-ab", `left:12px;top:${y}px;width:0;height:4px;border-radius:2px;background:var(--primary)`)}${D(`${key}k`, "sc-ab", `left:0;top:${y - 5}px;width:14px;height:14px;border-radius:50%;background:var(--white)`)}`;
	const setSlider = (root, key, value) => {
		const f = root.querySelector(`[data-k="${key}f"]`);
		const k = root.querySelector(`[data-k="${key}k"]`);
		f.style.width = `${value * 224}px`;
		k.style.left = `${12 + value * 224 - 7}px`;
	};

	const wave = (w, h, bg, seed = 1, extra = "") =>
		Array.from({ length: Math.floor(w / 4) }, (_, i) => {
			const a = 0.2 + 0.8 * Math.abs(Math.sin(i * 0.37 + seed) * Math.cos(i * 0.13 + seed * 2.1));
			const bh = Math.max(2, a * h);
			return R(i * 4 + 1, (h - bh) / 2, 2, bh, bg, 1, extra);
		}).join("");

	const recBar = (key, left, top) =>
		D(
			key,
			"sc-ab sc-recbar",
			`left:${left}px;top:${top}px`,
			`<i class="sc-dot" data-k="${key}d"></i><span class="tnum" data-k="${key}t">00:12</span><span class="sc-rb">${icon("pause", "sm")}</span><span class="sc-rb stop" data-k="${key}s"><i></i></span>`,
		);

	const smoothScene = (root) => {
		const loop = 6000;
		const period = 300;
		const heights = [150, 96, 190, 120];
		const pillars = Array.from({ length: 12 }, (_, i) =>
			R(i * 75 + 20, 280 - heights[i % 4], 44, heights[i % 4], i % 2 ? "neutral-5" : "neutral-6", 6),
		).join("");
		const far = Array.from({ length: 8 }, (_, i) =>
			R(i * 150, 150 - (i % 2 ? 40 : 70), 120, i % 2 ? 40 : 70, "neutral-3", 60),
		).join("");
		const game = `<div class="sc-ab sc-game">${R(0, 0, 600, 338, "neutral-2")}${D("far", "sc-ab", "left:0;top:60px;width:1200px;height:150px", far)}${R(0, 280, 600, 58, "neutral-4")}${D("near", "sc-ab", "left:0;top:0;width:1200px;height:338px", pillars)}${D("hero", "sc-ab", "left:150px;top:236px;width:36px;height:36px;border-radius:8px;background:var(--primary)")}${D("frame", "sc-ab", "inset:0;border-radius:10px;box-shadow:inset 0 0 0 3px var(--recording)")}</div>`;
		const bars = Array.from({ length: 42 }, (_, i) =>
			D(`fb${i}`, "sc-ab", `left:0;top:0;width:4px;border-radius:2px;background:var(--primary)`),
		).join("");
		const gpu = `<div class="sc-ab sc-card2" style="left:672px;top:84px;width:248px;height:132px"><div class="sc-ab sc-hd" style="left:16px;top:14px">${icon("gauge", "sm")}GPU</div><div class="sc-ab sc-num tnum" data-k="gp" style="left:16px;top:40px"></div>${R(16, 106, 216, 8, "secondary", 4)}${D("gb", "sc-ab", "left:16px;top:106px;height:8px;border-radius:4px;background:var(--track-input)")}</div>`;
		const rec = `<div class="sc-ab sc-card2" style="left:672px;top:232px;width:248px;height:166px"><div class="sc-ab sc-hd" style="left:16px;top:14px">${icon("video", "sm")}<span class="tnum">60 fps</span></div><div class="sc-ab" style="left:16px;top:44px;width:216px;height:70px;overflow:hidden">${R(0, 34, 216, 1, "border")}${bars}</div><div class="sc-ab sc-hd" style="left:16px;top:128px">${icon("film", "sm")}<span class="tnum" data-k="fc"></span></div></div>`;
		root.innerHTML = `${game}${recBar("rb", 210, 30)}${gpu}${rec}`;
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const seek = (t) => {
			const x = t / loop;
			q("near").style.transform = `translateX(${-((x * 4 * period) % period)}px)`;
			q("far").style.transform = `translateX(${-((x * 2 * 150) % 150)}px)`;
			const hop = Math.abs(Math.sin(x * Math.PI * 8));
			q("hero").style.transform = `translateY(${-hop * 46}px) rotate(${x * 1440}deg)`;
			const g = 97 + Math.round(2 * Math.abs(Math.sin(x * Math.PI * 6)));
			q("gp").textContent = `${g}%`;
			q("gb").style.width = `${(g / 100) * 216}px`;
			const shift = t / 100;
			const whole = Math.floor(shift);
			for (let i = 0; i < 42; i += 1) {
				const n = whole + i;
				const h = 30 + ((n * 7) % 5) * 0.6;
				const bar = q(`fb${i}`);
				bar.style.height = `${h}px`;
				bar.style.transform = `translate(${i * 6 - (shift - whole) * 6}px,${70 - h}px)`;
			}
			q("fc").textContent = `${(720 + Math.floor(t * 0.06)).toLocaleString("en-US")}`;
			const sec = 12 + Math.floor(t / 1000);
			q("rbt").textContent = `00:${String(sec).padStart(2, "0")}`;
			show(q("rbd"), Math.floor(t / 500) % 2 === 0 ? 1 : 0.35);
		};
		return { loop, seek };
	};

	const menuRow = (key, name, w = 90) =>
		D(key, "sc-ab sc-mrow", "", `${icon(name, "sm")}${R(30, 11, w, 8, "neutral-8", 4)}`);

	const detach = (root) => {
		const loop = 6000;
		const clipX = 40;
		const clipW = 520;
		const lane = (key, bg, seed) =>
			D(key, "sc-ab", `left:${clipX}px;top:0;width:${clipW}px;height:28px;border-radius:4px;background:var(--${bg});overflow:hidden`, `<div class="sc-ab" style="left:6px;top:4px;width:${clipW - 12}px;height:20px">${wave(clipW - 12, 20, "white", seed, "opacity:.55")}</div>`);
		root.innerHTML = frame({
			canvas: picA(),
			panel: `${R(12, 16, 90, 8, "neutral-8", 4)}<div class="sc-ab sc-hd" style="left:12px;top:44px">${icon("mic", "sm")}</div>${R(40, 49, 70, 8, "neutral-7", 4)}${slider("mv", 80)}<div class="sc-ab sc-hd" style="left:12px;top:108px">${icon("volume-2", "sm")}</div>${R(40, 113, 80, 8, "neutral-7", 4)}${slider("sv", 144)}${R(12, 180, 224, 28, "secondary", 8)}${R(12, 220, 224, 28, "secondary", 8)}`,
			rows: [
				{
					icon: "video",
					lane: `${D("vc", "sc-ab", `left:${clipX}px;top:0;width:${clipW}px;height:28px;border-radius:4px;background:var(--track-shot);overflow:hidden`, `${R(10, 6, 90, 8, "white", 4, "opacity:.25")}${D("vw", "sc-ab", `left:6px;top:16px;width:${clipW - 12}px;height:10px`, wave(clipW - 12, 10, "white", 1, "opacity:.45"))}${D("mute", "sc-ab", "right:8px;top:6px;color:var(--white);opacity:0", icon("volume-x", "sm"))}`)}`,
				},
				{ icon: "mic", dash: true, lane: lane("ms", "track-audio", 1) },
				{ icon: "volume-2", dash: true, lane: lane("ss", "track-scene", 3) },
			],
		});
		const menuTop = 288;
		root.insertAdjacentHTML(
			"beforeend",
			`${D("menu", "sc-ab sc-menu2", `left:372px;top:${menuTop}px;transform-origin:0 100%`, `${menuRow("m0", "scissors", 70)}${menuRow("m1", "copy", 60)}${menuRow("m2", "zap", 100)}${menuRow("m3", "square-split-horizontal", 84)}${menuRow("m4", "trash", 56)}`)}${cursor("cur")}`,
		);
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		[0, 1, 2, 3, 4].forEach((i) => {
			q(`m${i}`).style.top = `${6 + i * 30}px`;
		});
		const rowY = (i) => 416 + 22 + i * 34 + 14;
		const cx = [
			[0, 620],
			[200, 620],
			[750, 366],
			[1050, 366],
			[1350, 400],
			[2000, 400],
			[2800, 300],
			[3000, 300],
			[3900, 420],
			[4300, 420],
			[4800, 300],
		];
		const cy = [
			[0, 330],
			[200, 330],
			[750, rowY(0)],
			[1050, rowY(0)],
			[1350, menuTop + 6 + 3 * 30 + 15],
			[2000, menuTop + 6 + 3 * 30 + 15],
			[2800, rowY(1)],
			[3000, rowY(1)],
			[3900, rowY(1)],
			[4300, rowY(1)],
			[4800, 300],
		];
		const seek = (t) => {
			const menuIn = gate(t, 850, 1800, 160);
			const menu = q("menu");
			show(menu, menuIn);
			menu.style.transform = `scale(${lerp(0.96, 1, menuIn)})`;
			q("m3").classList.toggle("on", t >= 1350 && t < 1800);
			const split = ramp(t, 1800, 2500) * (1 - ramp(t, 5300, 5900));
			const split2 = ramp(t, 1900, 2600) * (1 - ramp(t, 5300, 5900));
			const drag = track(t, [
				[3000, 0],
				[3900, 120],
			]) * (t < 5900 ? 1 : 0);
			q("ms").style.transform = `translate(${drag}px,${(1 - split) * -34}px)`;
			show(q("ms"), split);
			q("ss").style.transform = `translateY(${(1 - split2) * -68}px)`;
			show(q("ss"), split2);
			show(q("vw"), 1 - 0.85 * split);
			show(q("mute"), split);
			const picked = t >= 3000 && t < 5300;
			q("ms").style.boxShadow = picked ? "0 0 0 2px var(--white)" : "none";
			setSlider(root, "mv", picked ? lerp(0.55, 0.85, ramp(t, 4300, 4900)) : 0.55);
			setSlider(root, "sv", 0.7);
			const cur = q("cur");
			const press = Math.max(pulse(t, 800, 120), pulse(t, 1700, 120), t >= 3000 && t < 3900 ? 1 : 0);
			at(cur, track(t, cx) - 1.4, track(t, cy) - 1.4);
			cur.style.transformOrigin = "1.4px 1.4px";
			cur.style.transform += ` scale(${1 - 0.12 * press})`;
			show(cur, gate(t, 100, 4800, 200));
			at(q("ph"), lanePos(t, loop) * 0.6 + 40, 0);
		};
		return { loop, seek };
	};

	const speedScene = (root) => {
		const loop = 5000;
		const presets = ["0.25", "0.5", "0.75", "1", "1.25", "1.5", "2", "4", "8"];
		const base = 400;
		const chip = (i) => {
			const col = i % 5;
			const row = Math.floor(i / 5);
			return D(`p${i}`, "sc-ab sc-spd tnum", `left:${12 + col * 46}px;top:${44 + row * 36}px`, `${presets[i]}×`);
		};
		const panel = `${R(12, 18, 60, 8, "neutral-8", 4)}${presets.map((_, i) => chip(i)).join("")}${D("in", "sc-ab sc-spd in tnum", `left:${12 + 4 * 46}px;top:80px`, "")}${R(12, 140, 90, 8, "neutral-8", 4)}${R(12, 164, 224, 28, "secondary", 8)}${R(12, 204, 224, 28, "secondary", 8)}`;
		root.innerHTML = frame({
			canvas: `${picA()}${D("big", "sc-ab sc-bigtag tnum", "right:20px;bottom:20px", "")}`,
			panel,
			rows: [
				{
					icon: "video",
					lane: D("clip", "sc-ab", `left:0;top:0;width:${base}px;height:28px;border-radius:4px;background:var(--track-shot);overflow:hidden`, `${R(10, 10, 80, 8, "white", 4, "opacity:.25")}${D("tag", "sc-ab sc-tag tnum", "right:6px;top:5px", "")}`),
				},
				{
					icon: "volume-2",
					lane: D("aud", "sc-ab", `left:0;top:0;width:${base}px;height:28px;border-radius:4px;background:var(--track-audio);overflow:hidden`, `<div class="sc-ab" style="left:6px;top:4px;width:840px;height:20px">${wave(840, 20, "white", 2, "opacity:.5")}</div>`),
				},
				{
					icon: "type",
					lane: `${R(20, 4, 120, 20, "track-text", 4)}${R(300, 4, 160, 20, "track-text", 4)}`,
				},
			],
		});
		root.insertAdjacentHTML("beforeend", cursor("cur"));
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const chipAt = (col, row) => [712 + 12 + col * 46 + 20, 36 + 44 + row * 36 + 14];
		const [ix, iy] = chipAt(4, 1);
		const [ax, ay] = chipAt(2, 0);
		const [bx, by] = chipAt(3, 0);
		const cx = [
			[0, 560],
			[150, 560],
			[800, ix],
			[2300, ix],
			[2900, ax],
			[3900, ax],
			[4300, bx],
			[4800, bx],
		];
		const cy = [
			[0, 300],
			[150, 300],
			[800, iy],
			[2300, iy],
			[2900, ay],
			[3900, ay],
			[4300, by],
			[4800, by],
		];
		const speedAt = (t) => (t < 1700 ? 1 : t < 3000 ? 2.5 : t < 4400 ? 0.75 : 1);
		const typedAt = [
			[1050, "2"],
			[1200, "2."],
			[1350, "2.5"],
		];
		const seek = (t) => {
			const sp = speedAt(t);
			const changes = [
				[1700, 1, 2.5],
				[3000, 2.5, 0.75],
				[4400, 0.75, 1],
			];
			let w = base;
			for (const [t0, from, to] of changes) {
				if (t >= t0) w = spring(t, t0, base / from, base / to, 16, 0.7);
			}
			q("clip").style.width = `${w}px`;
			q("aud").style.width = `${w}px`;
			const label = sp === 1 ? "" : `${sp}×`;
			q("tag").textContent = label;
			const tagIn = sp === 1 ? 0 : 1;
			show(q("tag"), tagIn);
			const big = q("big");
			big.textContent = label || "1×";
			const pop = Math.max(pulse(t, 1700, 900), pulse(t, 3000, 900));
			show(big, pop);
			big.style.transform = `scale(${lerp(0.9, 1, pop)})`;
			const typed = typedAt.filter(([p]) => t >= p).pop();
			const editing = t >= 900 && t < 1700;
			const caret = Math.floor(t / 400) % 2 === 0 ? "▍" : "";
			const input = q("in");
			input.textContent = editing ? `${typed ? typed[1] : ""}${caret}` : t >= 1700 && t < 3000 ? "2.5×" : "";
			input.classList.toggle("focus", editing);
			input.classList.toggle("on", t >= 1700 && t < 3000);
			presets.forEach((p, i) => {
				q(`p${i}`).classList.toggle("on", Number(p) === sp && !(t >= 1700 && t < 3000));
			});
			const cur = q("cur");
			const press = Math.max(pulse(t, 900, 120), pulse(t, 3000, 120), pulse(t, 4400, 120));
			at(cur, track(t, cx) - 1.4, track(t, cy) - 1.4);
			cur.style.transformOrigin = "1.4px 1.4px";
			cur.style.transform += ` scale(${1 - 0.12 * press})`;
			show(cur, gate(t, 100, 4800, 200));
			at(q("ph"), Math.min(w, LANE.w) * ((t % 2500) / 2500), 0);
		};
		return { loop, seek };
	};

	const fileRow = (key, top, name, size, extra = "") =>
		D(key, "sc-ab sc-frow", `top:${top}px;${extra}`, `<span class="sc-fi">${icon("film", "sm")}</span><span class="sc-fn">${name}</span><span class="sc-fs tnum">${size}</span>`);

	const mp4Scene = (root) => {
		const loop = 5000;
		const thumb = (w) => `<div class="sc-ab" style="left:0;top:0;width:640px;height:360px;transform:scale(${w / 640});transform-origin:0 0">${picA()}</div>`;
		const folder = `<div class="sc-ab sc-win2" style="left:40px;top:120px;width:420px;height:380px"><div class="sc-ab sc-whd">${icon("folder-open", "sm")}<span>Recordings</span></div>${D("list", "sc-ab", "left:0;top:44px;width:420px;height:336px", `${D("nf", "sc-ab", "left:0;top:0;width:420px;height:48px", fileRow("nfr", 0, "Demo.mp4", "12 MB"))}${D("old", "sc-ab", "left:0;top:0;width:420px", `${fileRow("o1", 0, "Standup.mp4", "48 MB")}${fileRow("o2", 48, "Bug repro.mp4", "9 MB")}${fileRow("o3", 96, "Walkthrough.mp4", "131 MB")}`)}`)}</div>`;
		const chat = `<div class="sc-ab sc-win2" style="left:500px;top:120px;width:420px;height:380px"><div class="sc-ab sc-whd">${icon("app-window", "sm")}${R(40, 18, 90, 8, "neutral-7", 4)}</div>${R(20, 64, 210, 34, "secondary", 12)}${R(190, 112, 210, 34, "klein-6", 12)}${R(20, 160, 160, 34, "secondary", 12)}${D("att", "sc-ab sc-att", "left:180px;top:214px", `${thumb(220)}<div class="sc-ab sc-c" style="inset:0"><span class="sc-playb">${icon("play")}</span></div><span class="sc-ab sc-badge" style="left:8px;bottom:8px">MP4</span>`)}${D("drop", "sc-ab", "inset:44px 0 0 0;border:2px dashed var(--primary);border-radius:0 0 12px 12px;opacity:0")}</div>`;
		root.innerHTML = `${folder}${chat}${recBar("rb", 330, 36)}${D("ghost", "sc-ab sc-att ghost", "left:0;top:0", `${thumb(160)}<span class="sc-ab sc-badge" style="left:6px;bottom:6px">MP4</span>`)}${cursor("cur")}`;
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const stopX = 330 + 252;
		const rowX = 200;
		const rowY = 120 + 44 + 24;
		const dropX = 700;
		const dropY = 330;
		const cx = [
			[0, 700],
			[150, 700],
			[800, stopX],
			[1150, stopX],
			[1900, rowX],
			[2300, rowX],
			[3200, dropX],
			[3700, dropX],
			[4300, 760],
		];
		const cy = [
			[0, 90],
			[150, 90],
			[800, 60],
			[1150, 60],
			[1900, rowY],
			[2300, rowY],
			[3200, dropY],
			[3700, dropY],
			[4300, 420],
		];
		const seek = (t) => {
			const end = 1 - ramp(t, 4500, 4950);
			const barOn = 1 - ramp(t, 1000, 1250);
			const rb = q("rb");
			show(rb, barOn * (t < 4500 ? 1 : 0) + ramp(t, 4600, 4950));
			rb.style.transform = `translateY(${(1 - barOn) * -10}px)`;
			q("rbt").textContent = `00:0${Math.min(8, 6 + Math.floor(t / 400))}`;
			show(q("rbd"), Math.floor(t / 500) % 2 === 0 ? 1 : 0.35);
			q("rbs").classList.toggle("on", pulse(t, 950, 100) > 0.5);
			const added = ramp(t, 1250, 1600) * end;
			q("old").style.transform = `translateY(${added * 48}px)`;
			show(q("nf"), added);
			q("nfr").classList.toggle("on", t >= 1250 && t < 4500);
			const carrying = t >= 2300 && t < 3250;
			const g = q("ghost");
			show(g, carrying ? 0.92 : 0);
			at(g, track(t, cx) - 40, track(t, cy) - 30);
			show(q("drop"), carrying ? ramp(t, 2700, 2900) : 0);
			const att = q("att");
			const landed = ramp(t, 3250, 3550) * end;
			show(att, landed);
			att.style.transform = `scale(${lerp(0.94, 1, landed)})`;
			const cur = q("cur");
			const press = Math.max(pulse(t, 950, 120), carrying ? 1 : 0);
			at(cur, track(t, cx) - 1.4, track(t, cy) - 1.4);
			cur.style.transformOrigin = "1.4px 1.4px";
			cur.style.transform += ` scale(${1 - 0.12 * press})`;
			show(cur, gate(t, 100, 4400, 200));
		};
		return { loop, seek };
	};

	const libraryScene = (root) => {
		const loop = 5000;
		const slot = (i) => [196 + (i % 3) * 248, 92 + Math.floor(i / 3) * 196];
		const pics = [picA, picB, picA, picB, picA, picB];
		const shift = [0, 120, 40, 200, 80, 160];
		const card = (key, i, inner) => {
			const [x, y] = slot(i);
			return D(key, "sc-ab sc-lcard", `left:${x}px;top:${y}px`, `<div class="sc-ab" style="left:0;top:0;width:232px;height:130px;overflow:hidden;border-radius:8px 8px 0 0"><div class="sc-ab" style="left:${-shift[i] * 0.2}px;top:0;width:640px;height:360px;transform:scale(0.3625);transform-origin:0 0">${pics[i]()}</div></div>${inner}`);
		};
		const meta = (w) => `${R(12, 144, w, 8, "neutral-8", 4)}${R(12, 162, 60, 6, "neutral-6", 3)}`;
		const cards = [0, 1, 2, 3, 4].map((i) => card(`c${i}`, i, meta(90 + (i % 3) * 20))).join("");
		const fresh = card("cn", 0, `${R(12, 144, 110, 8, "neutral-10", 4)}${R(12, 162, 60, 6, "neutral-6", 3)}<span class="sc-ab sc-stat" style="right:10px;top:138px">${icon("download", "sm")}</span>`);
		const side = [
			["layout-grid", 60],
			["video", 76],
			["film", 50],
			["download", 70],
		]
			.map(([name, w], i) => D(`s${i}`, "sc-ab sc-side", `top:${56 + i * 36}px`, `${icon(name, "sm")}${R(30, 12, w, 8, "neutral-8", 4)}`))
			.join("");
		const tabs = [56, 44, 64]
			.map((w, i) => D(`f${i}`, "sc-ab sc-ftab", `left:${196 + i * 84}px;top:52px;width:76px`, R(14, 10, w - 20, 8, "neutral-8", 4)))
			.join("");
		root.innerHTML = `<div class="sc-ab sc-bar">${D("logo", "sc-ab sc-logo", "")}${R(44, 14, 110, 8, "neutral-7", 4)}</div><div class="sc-ab" style="left:0;top:36px;width:176px;height:504px;border-right:1px solid var(--border);background:var(--card)">${side}</div>${tabs}${cards}${fresh}${D("toast", "sc-ab sc-toast", "left:600px;top:470px", `<span class="sc-ab" data-k="ti" style="left:14px;top:14px;color:var(--muted-foreground)">${icon("download", "sm")}</span><span class="sc-ab" data-k="tc" style="left:14px;top:14px;color:var(--success-text);opacity:0">${icon("circle-check", "sm")}</span>${R(44, 12, 120, 8, "neutral-8", 4)}${R(44, 28, 240, 5, "neutral-6", 3)}${D("tp", "sc-ab", "left:44px;top:28px;height:5px;width:0;border-radius:3px;background:var(--primary)")}<span class="sc-ab tnum" data-k="tn" style="right:14px;top:8px;font-size:13px;color:var(--muted-foreground)"></span>`)}`;
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const seek = (t) => {
			const toast = q("toast");
			const tIn = gate(t, 300, 2900, 200);
			show(toast, tIn);
			toast.style.transform = `translateY(${(1 - tIn) * 12}px)`;
			const p = span(t, 400, 2100);
			q("tp").style.width = `${p * 240}px`;
			q("tn").textContent = `${Math.round(p * 100)}%`;
			const done = t >= 2100 ? 1 : 0;
			show(q("ti"), 1 - done);
			show(q("tc"), done);
			const move = ramp(t, 2300, 2800) * (1 - ramp(t, 4400, 4900));
			[0, 1, 2, 3, 4].forEach((i) => {
				const [x0, y0] = slot(i);
				const [x1, y1] = slot(i + 1);
				const c = q(`c${i}`);
				c.style.transform = `translate(${(x1 - x0) * move}px,${(y1 - y0) * move}px)`;
				show(c, 1);
			});
			const n = q("cn");
			const appear = ramp(t, 2600, 3000) * (1 - ramp(t, 4400, 4800));
			show(n, appear);
			n.style.transform = `scale(${lerp(0.92, 1, appear)})`;
			n.classList.toggle("on", t >= 2900 && t < 4600);
			q("s0").classList.add("on");
			q("f0").classList.add("on");
		};
		return { loop, seek };
	};

	const scenes = [
		{ id: "smooth", loop: 6000, make: smoothScene },
		{ id: "detach", loop: 6000, make: detach },
		{ id: "speed", loop: 5000, make: speedScene },
		{ id: "mp4", loop: 5000, make: mp4Scene },
		{ id: "library", loop: 5000, make: libraryScene },
	];

	const build = (host, index) => {
		host.innerHTML = "";
		const root = document.createElement("div");
		root.className = "sc";
		host.appendChild(root);
		const scene = scenes[index].make(root);
		scene.seek(0);
		return { root, loop: scene.loop, seek: scene.seek };
	};

	return { scenes, build, width: 960, height: 540 };
})();
