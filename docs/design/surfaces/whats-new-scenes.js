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
	const CC = (x, y, w, h, extra = "") =>
		`<i class="sc-r" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;background:currentColor;${extra}"></i>`;
	const D = (key, cls, style, inner = "") =>
		`<div class="${cls}" data-k="${key}" style="${style}">${inner}</div>`;
	const cursor = (key) =>
		`<svg class="sc-ab sc-cur" data-k="${key}" style="left:0;top:0" viewBox="0 0 14 20" aria-hidden="true"><path d="M1 1 L1 16 L5 12.5 L8 19 L10.5 18 L7.5 11.5 L13 11.5 Z"/></svg>`;
	const big = (name, size) =>
		`<div class="sc-big" style="width:${size}px;height:${size}px">${icon(name)}</div>`;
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

	const layoutGlyph = (kind) =>
		`<div class="sc-lg">${
			{
				side: CC(11.5, 0, 1.5, 17),
				stack: CC(0, 7.5, 25, 1.5),
				pip: CC(13, 8, 10, 7, "border-radius:2px"),
				wipe: `${CC(13, 0, 12, 17, "opacity:.5")}${CC(12, 0, 1.5, 17)}`,
			}[kind]
		}</div>`;

	const compare = (root) => {
		const loop = 6000;
		const kinds = ["side", "stack", "pip", "wipe"];
		const side = (x) => [0, 0, x, 1, x, 0, 1 - x, 1, 1, 1, 0, x];
		const wipe = (x) => [0, 0, 1, 1, x, 0, 1 - x, 1, 1, 1, 0, x];
		const stack = [0, 0, 1, 0.5, 0, 0.5, 1, 0.5, 0, 0, 0, 0.5];
		const pip = [0, 0, 1, 1, 0.62, 0.6, 0.34, 0.34, 0, 0, 1, 0.5];
		const layout = [
			[0, side(0.5)],
			[450, side(0.5)],
			[1000, side(0.34)],
			[1300, side(0.34)],
			[1800, side(0.5)],
			[2000, side(0.5)],
			[2500, stack],
			[3200, stack],
			[3700, pip],
			[4300, pip],
			[4800, wipe(0.42)],
			[5150, wipe(0.66)],
			[5400, wipe(0.66)],
			[6000, side(0.5)],
		];
		const bounds = [0, 0.375, 0.575, 0.758, 1];
		const canvas = `${D("ca", "sc-ab", "overflow:hidden", D("pa", "sc-ab", "left:0;top:0;width:640px;height:360px;transform-origin:0 0", picA()))}${D("cb", "sc-ab", "overflow:hidden", D("pb", "sc-ab", "left:0;top:0;width:640px;height:360px;transform-origin:0 0", picB()))}${D("ln", "sc-ab sc-line", "left:0;top:0;height:360px;margin-left:-1px")}${D("hd", "sc-ab sc-handle", "left:0;top:0;margin:-20px 0 0 -11px", icon("grip-vertical", "sm"))}`;
		const panel = `${kinds.map((k, i) => D(`lb${i}`, "sc-ab sc-lgb", `left:${12 + i * 58}px;top:12px`, layoutGlyph(k))).join("")}${R(12, 72, 70, 8, "neutral-8", 4)}${slider("dv", 104)}${R(12, 132, 90, 8, "neutral-8", 4)}${slider("s2", 164)}${R(12, 192, 60, 8, "neutral-8", 4)}${R(12, 212, 224, 28, "secondary", 8)}${R(12, 252, 224, 28, "secondary", 8)}`;
		const segs = kinds
			.map((k, i) =>
				D(
					`sg${i}`,
					"sc-ab sc-seglg",
					`left:${bounds[i] * LANE.w + 2}px;top:0;width:${(bounds[i + 1] - bounds[i]) * LANE.w - 4}px`,
					layoutGlyph(k),
				),
			)
			.join("");
		root.innerHTML = frame({
			canvas: `${canvas}`,
			panel,
			rows: [
				{
					icon: "video",
					lane: `${R(0, 0, LANE.w, 28, "track-shot", 4)}${R(10, 8, 90, 12, "white", 4, "opacity:.25")}${R(140, 8, 60, 12, "white", 4, "opacity:.18")}${R(420, 8, 120, 12, "white", 4, "opacity:.2")}${R(700, 8, 70, 12, "white", 4, "opacity:.18")}`,
				},
				{
					icon: "columns-2",
					lane: `${R(0, 0, LANE.w, 28, "track-scene", 4)}${R(10, 8, 120, 12, "white", 4, "opacity:.22")}${R(300, 8, 70, 12, "white", 4, "opacity:.18")}${R(560, 8, 100, 12, "white", 4, "opacity:.2")}`,
				},
				{ icon: "layout-grid", lane: segs },
			],
		});
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const ca = q("ca");
		const cb = q("cb");
		const pa = q("pa");
		const pb = q("pb");
		const line = q("ln");
		const handle = q("hd");
		root.insertAdjacentHTML("beforeend", cursor("cur"));
		const cursorEl = q("cur");
		const place = (clip, pic, [x, y, w, h], al) => {
			const rx = x * 640;
			const ry = y * 360;
			const rw = w * 640;
			const rh = h * 360;
			const s = lerp(Math.max(rw / 640, rh / 360), 1, al);
			clip.style.left = `${rx}px`;
			clip.style.top = `${ry}px`;
			clip.style.width = `${rw}px`;
			clip.style.height = `${rh}px`;
			pic.style.transform = `translate(${lerp(rw / 2 - 320 * s, -rx, al)}px,${lerp(rh / 2 - 180 * s, -ry, al)}px) scale(${s})`;
		};
		const seek = (t) => {
			const l = track(t, layout);
			place(ca, pa, l.slice(0, 4), l[8]);
			place(cb, pb, l.slice(4, 8), l[8]);
			const pipw = l[10];
			cb.style.borderRadius = `${pipw * 10}px`;
			cb.style.boxShadow = `0 0 0 ${2 * pipw}px var(--neutral-12), 0 8px 24px oklch(0 0 0 / ${0.5 * pipw})`;
			const bx = l[4] * 640;
			line.style.left = `${bx}px`;
			show(line, l[9]);
			handle.style.left = `${bx}px`;
			handle.style.top = "180px";
			show(handle, l[9]);
			const dragging = (t >= 450 && t < 1000) || (t >= 1300 && t < 1800);
			handle.classList.toggle("on", dragging);
			const follow = t >= 450 && t <= 1850;
			const baseX = track(t, [
				[0, 560],
				[450, 368],
				[1850, 368],
				[2100, 440],
			]);
			const baseY = track(t, [
				[0, 300],
				[450, 232],
				[1850, 232],
				[2100, 300],
			]);
			const cx = follow ? 48 + bx : baseX;
			at(cursorEl, cx - 1.4, baseY - 1.4);
			cursorEl.style.transformOrigin = "1.4px 1.4px";
			cursorEl.style.transform += ` scale(${dragging ? 0.88 : 1})`;
			show(
				cursorEl,
				track(t, [
					[0, 0],
					[250, 1],
					[1850, 1],
					[2150, 0],
				]),
			);
			const index = bounds.findIndex((b, i) => t / loop < bounds[i + 1]);
			kinds.forEach((_, i) => {
				q(`sg${i}`).classList.toggle("on", i === index);
				q(`lb${i}`).classList.toggle("on", i === index);
			});
			setSlider(root, "dv", l[11]);
			setSlider(root, "s2", 0.7);
			at(q("ph"), lanePos(t, loop), 0);
		};
		return { loop, seek };
	};

	const looks = [
		["klein-9", "neutral-2", 10, 6, 1],
		["neutral-12", "neutral-3", 12, 2, 0],
		["amber-solid", "neutral-2", 8, 8, 1],
		["green-solid", "neutral-1", 14, 4, 1],
		["klein-3", "neutral-3", 6, 10, 0],
		["track-style", "neutral-2", 10, 10, 1],
		["track-audio", "neutral-3", 12, 6, 1],
		["neutral-5", "neutral-2", 4, 4, 0],
	];

	const lookLayer = (key, [bg, win, pad, rad, shadow]) => {
		const x = pad * 6.15;
		const y = pad * 6;
		const w = 640 - 2 * x;
		const h = 360 - 2 * y;
		return D(
			key,
			"sc-ab",
			`left:0;top:0;width:640px;height:360px;background:var(--${bg})`,
			`<div class="sc-ab ${shadow ? "sc-wsh" : ""}" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;border-radius:${rad * 6}px;overflow:hidden;background:var(--${win})">${R(0, 0, w, 30, "neutral-4")}${R(14, 11, 8, 8, "neutral-8", 4)}${R(28, 11, 8, 8, "neutral-6", 4)}${R(28, 54, w * 0.35, 14, "neutral-6", 4)}${R(28, 82, w * 0.62, 8, "neutral-5", 4)}${R(28, 100, w * 0.5, 8, "neutral-5", 4)}</div>`,
		);
	};

	const lookCard = (i, [bg, win, pad, rad, shadow]) => {
		const col = i & 1;
		const row = i >> 1;
		return `<div class="sc-ab sc-look" data-k="lc${i}" style="left:${8 + col * 112}px;top:${34 + row * 68}px;background:var(--${bg})"><div class="sc-ab" style="left:${pad}px;top:${pad}px;width:${104 - 2 * pad}px;height:${60 - 2 * pad}px;border-radius:${rad}px;background:var(--${win});${shadow ? "box-shadow:0 2px 6px oklch(0 0 0 / 0.5)" : ""}">${R(0, 0, 104 - 2 * pad, 7, "neutral-4")}</div><div class="sc-ab" data-k="ck${i}" style="right:4px;top:4px;opacity:0;color:var(--white)">${icon("circle-check", "sm")}</div></div>`;
	};

	const blank = (root) => {
		const loop = 5000;
		const hover = [
			[3, 1250, 1900],
			[4, 1900, 2550],
			[1, 2550, 4400],
		];
		const cardCenter = (i) => [
			716 + 8 + (i & 1) * 112 + 52,
			86 + 34 + (i >> 1) * 68 + 30,
		];
		const start = `${D("st", "sc-ab", "left:0;top:0;width:640px;height:360px;background:var(--preview)")}<div class="sc-ab" style="left:28px;top:28px;width:584px;height:304px;border:2px dashed var(--border-strong);border-radius:14px"></div><div class="sc-ab sc-c" style="left:260px;top:92px;width:120px;height:80px;color:var(--muted-foreground)">${big("film", 44)}</div><div class="sc-ab sc-c" style="left:218px;top:206px;width:90px;height:34px;border-radius:8px;background:var(--secondary);color:var(--muted-foreground)">${icon("video", "sm")}</div><div class="sc-ab sc-c" style="left:332px;top:206px;width:90px;height:34px;border-radius:8px;background:var(--secondary);color:var(--muted-foreground)">${icon("import", "sm")}</div>`;
		const canvas = `${start}${looks.map((look, i) => lookLayer(`lk${i}`, look)).join("")}`;
		const panel = `${D("pb", "sc-ab", "left:12px;top:12px;width:224px;height:32px;border-radius:8px;background:var(--secondary);color:var(--muted-foreground)", `<div class="sc-ab" style="left:10px;top:9px">${icon("wand-sparkles", "sm")}</div>${R(34, 12, 70, 8, "neutral-8", 4)}<div class="sc-ab" style="right:10px;top:9px">${icon("chevron-down", "sm")}</div>`)}${R(12, 64, 70, 8, "neutral-8", 4)}${[0, 1, 2, 3].map((i) => `${R(12, 92 + i * 36, 224, 4, "border", 2)}${R(12, 92 + i * 36, 40 + i * 28, 4, "primary", 2)}${R(12 + 40 + i * 28 - 6, 87 + i * 36, 14, 14, "white", 7)}`).join("")}`;
		const lane = (n) => `<div class="sc-ab sc-c" style="inset:0;color:var(--faint-foreground)">${n ? "" : icon("plus", "sm")}</div>`;
		root.innerHTML = frame({
			canvas,
			panel,
			rows: [
				{ icon: "video", dash: true, lane: lane(0) },
				{ icon: "keyboard", dash: true, lane: lane(1) },
				{
					icon: "palette",
					dash: true,
					lane: `${lane(1)}${D("sty", "sc-ab", "left:0;top:0;height:28px;width:0;border-radius:4px;background:var(--track-style)")}`,
				},
			],
		});
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		root.insertAdjacentHTML(
			"beforeend",
			`${D("menu", "sc-ab sc-menu", "left:716px;top:86px;transform-origin:50% 0", `<div class="sc-ab" style="left:12px;top:5px;color:var(--muted-foreground)">${icon("wand-sparkles", "sm")}</div>${R(34, 10, 60, 8, "neutral-8", 4)}${looks.map((look, i) => lookCard(i, look)).join("")}`)}${cursor("cur")}`,
		);
		const menu = q("menu");
		const cursorEl = q("cur");
		const cx = [
			[0, 600],
			[200, 596],
			[800, 836],
			[1250, 836],
			[1300, 888],
			[1900, 776],
			[2550, 888],
			[3800, 888],
			[4100, 930],
		];
		const cy = [
			[0, 500],
			[200, 480],
			[800, 64],
			[1250, 64],
			[1300, 218],
			[1900, 286],
			[2550, 150],
			[3800, 150],
			[4100, 300],
		];
		const seek = (t) => {
			looks.forEach((_, i) => show(q(`lk${i}`), 0));
			const lead = hover.map(([i, a, b]) => ({ i, a, b }));
			lead.forEach(({ i, a, b }, order) => {
				const layer = q(`lk${i}`);
				layer.style.zIndex = order + 1;
				const incoming = ramp(t, a, a + 150);
				const outgoing = order < 2 ? ramp(t, b + 150, b + 160) : ramp(t, 4400, 4900);
				show(layer, incoming * (1 - outgoing));
			});
			const menuIn = gate(t, 800, 3800, 260);
			show(menu, menuIn);
			menu.style.transform = `scale(${lerp(0.96, 1, menuIn)})`;
			menu.style.pointerEvents = "none";
			looks.forEach((_, i) => {
				const hv = hover.find(([j]) => j === i);
				const on = hv && t >= hv[1] && t < (i === 1 ? 3800 : hv[2]);
				q(`lc${i}`).style.outlineColor = on ? "var(--primary)" : "transparent";
				const click = i === 1 ? pulse(t, 3300, 200) : 0;
				q(`lc${i}`).style.transform = `scale(${1 - 0.05 * click})`;
				show(q(`ck${i}`), i === 1 ? ramp(t, 3350, 3500) : 0);
			});
			const pressed = pulse(t, 900, 150);
			q("pb").style.background = pressed > 0.5 ? "var(--secondary-active)" : "var(--secondary)";
			at(cursorEl, track(t, cx) - 1.4, track(t, cy) - 1.4);
			const click = Math.max(pressed, i1(t));
			cursorEl.style.transformOrigin = "1.4px 1.4px";
			cursorEl.style.transform += ` scale(${1 - 0.12 * click})`;
			show(cursorEl, gate(t, 150, 4100, 150));
			const sty = ramp(t, 3500, 3900) * (1 - ramp(t, 4400, 4800));
			q("sty").style.width = `${sty * 560}px`;
			show(q("sty"), 1);
			at(q("ph"), -9999, 0);
		};
		const i1 = (t) => pulse(t, 3300, 120);
		return { loop, seek };
	};

	const sounds = [
		[0, 1, 0.4, 0.8, 0.3, 0.9, 0.5, 0.7, 0.3],
		[0.5, 0.6, 0.9, 0.4, 0.8, 0.3, 0.7, 0.5, 0.6],
		[0.3, 0.9, 0.3, 0.9, 0.3, 0.9, 0.3, 0.9, 0.3],
		[0.9, 0.5, 0.2, 0.7, 0.4, 0.2, 0.8, 0.3, 0.1],
		[0.2, 0.4, 0.7, 1, 0.7, 0.4, 0.2, 0.1, 0.1],
		[0.4, 0.4, 0.5, 0.5, 0.6, 0.5, 0.5, 0.4, 0.4],
	];

	const keycaps = (root) => {
		const loop = 5000;
		const groups = [
			{
				theme: "dark",
				keys: [
					["Ctrl", 84, 300, 420],
					["K", 56, 380, 300],
				],
				from: 200,
				to: 1000,
				tile: 0,
			},
			{
				theme: "light",
				keys: [
					["Ctrl", 84, 1250, 560],
					["Shift", 100, 1300, 520],
					["Z", 56, 1400, 340],
				],
				from: 1150,
				to: 1950,
				tile: 1,
			},
			{
				theme: "retro",
				keys: [
					["⌘", 64, 2150, 400],
					["K", 56, 2230, 300],
				],
				from: 2050,
				to: 2800,
				tile: 2,
			},
		];
		const typedAt = [2900, 3200, 3500, 3800, 4100];
		const word = "frame";
		const pressTimes = [
			...groups.flatMap((g) => g.keys.map((k) => k[2])),
			...typedAt,
		];
		const comboHtml = groups
			.map((g, gi) => {
				const total = g.keys.reduce((s, k) => s + k[1], 0) + 12 * (g.keys.length - 1);
				let x = (640 - total) / 2;
				const keys = g.keys
					.map(([label, w], ki) => {
						const html = `<div class="sc-ab" data-k="k${gi}-${ki}" style="left:${x}px;top:270px;width:${w}px;height:64px"><div class="sc-ks" style="width:${w}px"></div><div class="sc-kt" style="width:${w}px">${label}</div></div>`;
						x += w + 12;
						return html;
					})
					.join("");
				return D(`g${gi}`, `sc-ab sc-keys ${g.theme}`, "left:0;top:0;width:640px;height:360px", keys);
			})
			.join("");
		const typing = D(
			"gt",
			"sc-ab sc-keys dark",
			"left:0;top:0;width:640px;height:360px",
			`${D("typed", "sc-ab sc-typed", "left:0;top:206px")}<div class="sc-ab" data-k="tk" style="left:292px;top:270px;width:56px;height:64px"><div class="sc-ks" style="width:56px"></div><div class="sc-kt" style="width:56px" data-k="tkl"></div></div>`,
		);
		const tiles = sounds
			.map((bars, i) =>
				D(
					`t${i}`,
					"sc-ab sc-tile",
					`left:${12 + (i % 2) * 112}px;top:${64 + Math.floor(i / 2) * 64}px`,
					bars
						.map((h, b) => D(`t${i}b${b}`, "sc-ab", `left:${14 + b * 9}px;top:${28 - 14}px;width:5px;height:28px;border-radius:2px;background:currentColor;transform-origin:50% 50%`))
						.join(""),
				),
			)
			.join("");
		const meter = Array.from({ length: 12 }, (_, i) =>
			D(`m${i}`, "sc-ab", `left:${12 + i * 19}px;top:280px;width:12px;height:64px;border-radius:3px;background:var(--primary);transform-origin:50% 100%`),
		).join("");
		const themes = ["dark", "light", "retro"]
			.map((th, i) =>
				D(`th${i}`, "sc-ab", `left:${12 + i * 78}px;top:12px;width:70px;height:36px;border-radius:8px;background:var(--secondary);outline:2px solid transparent`, `${R(10, 8, 20, 20, th === "dark" ? "neutral-6" : th === "light" ? "neutral-12" : "amber-text", 5)}${R(36, 14, 24, 8, "neutral-8", 4)}`),
			)
			.join("");
		const panel = `${themes}${tiles}${meter}`;
		const rowInput = groups
			.map((g, gi) => D(`bi${gi}`, "sc-ab", `left:${lanePos(g.from, loop)}px;top:4px;height:20px;width:0;border-radius:4px;background:var(--track-input)`))
			.join("");
		const typedBlock = D("bit", "sc-ab", `left:${lanePos(2800, loop)}px;top:4px;height:20px;width:0;border-radius:4px;background:var(--track-input)`);
		const burst = pressTimes
			.map((p, i) => D(`bs${i}`, "sc-ab", `left:${lanePos(p, loop)}px;top:4px;width:12px;height:20px;background:var(--track-audio);clip-path:polygon(0 50%,15% 20%,30% 80%,45% 0,60% 100%,75% 30%,100% 50%)`))
			.join("");
		root.innerHTML = frame({
			canvas: `${picA()}${comboHtml}${typing}`,
			panel,
			rows: [
				{ icon: "video", lane: `${R(0, 0, LANE.w, 28, "track-shot", 4)}${R(10, 8, 90, 12, "white", 4, "opacity:.25")}${R(300, 8, 60, 12, "white", 4, "opacity:.18")}${R(620, 8, 110, 12, "white", 4, "opacity:.2")}` },
				{ icon: "keyboard", lane: `${rowInput}${typedBlock}` },
				{ icon: "volume-2", lane: burst },
			],
		});
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const level = (t) =>
			clamp(
				pressTimes.reduce((s, p) => (t >= p && t - p < 700 ? s + Math.exp(-(t - p) / 110) : s), 0),
			);
		const seek = (t) => {
			const lvl = level(t);
			let active = 0;
			let activeTheme = 0;
			groups.forEach((g, gi) => {
				const alpha = gate(t, g.from, g.to, 140);
				const layer = q(`g${gi}`);
				show(layer, alpha);
				layer.style.transform = `translateY(${(1 - alpha) * 12}px)`;
				g.keys.forEach(([, , t0, hold], ki) => {
					q(`k${gi}-${ki}`).children[1].style.transform = `translateY(${6 * pulse(t, t0, hold)}px)`;
				});
				if (alpha > 0.4) {
					active = g.tile;
					activeTheme = gi;
				}
			});
			const typedAlpha = gate(t, 2800, 4800, 160);
			show(q("gt"), typedAlpha);
			const count = typedAt.filter((p) => t >= p).length;
			const caret = Math.floor(t / 400) % 2 === 0 ? "▍" : " ";
			const text = `${word.slice(0, count)}${count < word.length || t < 4500 ? caret : " "}`;
			const typed = q("typed");
			typed.textContent = text;
			const wide = Math.max(120, 26 + word.length * 12.5);
			typed.style.width = `${wide}px`;
			typed.style.left = `${(640 - wide) / 2}px`;
			const lastIndex = Math.max(0, count - 1);
			q("tkl").textContent = word[lastIndex].toUpperCase();
			const lastPress = typedAt[lastIndex];
			const depth = count === 0 ? 0 : pulse(t, lastPress, 260);
			q("tk").children[1].style.transform = `translateY(${6 * depth}px)`;
			if (typedAlpha > 0.4) {
				active = 3;
				activeTheme = -1;
			}
			sounds.forEach((bars, i) => {
				const tile = q(`t${i}`);
				tile.classList.toggle("on", i === active && (typedAlpha > 0.4 || groups.some((g, gi) => gate(t, g.from, g.to, 140) > 0.4)));
				bars.forEach((h, b) => {
					const live = i === active ? lvl : 0;
					q(`t${i}b${b}`).style.transform = `scaleY(${clamp(h * (0.3 + 0.7 * live) + 0.08, 0.1, 1)})`;
				});
			});
			for (let i = 0; i < 12; i += 1) {
				const h = 0.18 + 0.82 * lvl * (0.45 + 0.55 * Math.abs(Math.sin(i * 1.7 + 1)));
				q(`m${i}`).style.transform = `scaleY(${h})`;
			}
			[0, 1, 2].forEach((i) => {
				q(`th${i}`).style.outlineColor = activeTheme === i ? "var(--primary)" : "transparent";
			});
			groups.forEach((g, gi) => {
				q(`bi${gi}`).style.width = `${(clamp(t, g.from, g.to) - g.from) / loop * LANE.w}px`;
			});
			q("bit").style.width = `${(clamp(t, 2800, 4600) - 2800) / loop * LANE.w}px`;
			pressTimes.forEach((p, i) => show(q(`bs${i}`), ramp(t, p, p + 80)));
			at(q("ph"), lanePos(t, loop), 0);
		};
		return { loop, seek };
	};

	const worldHtml = () =>
		[
			R(0, 0, 640, 360, "neutral-3"),
			R(0, 0, 640, 28, "neutral-4"),
			R(12, 10, 8, 8, "neutral-8", 4),
			R(26, 10, 8, 8, "neutral-6", 4),
			R(0, 28, 100, 332, "neutral-2"),
			...[0, 1, 2, 3, 4, 5].map((i) =>
				R(12, 46 + i * 30, 76, 10, i === 2 ? "primary" : "neutral-6", 5),
			),
			R(124, 48, 200, 16, "neutral-11", 4, "opacity:.7"),
			R(124, 74, 280, 8, "neutral-6", 4),
			R(260, 138, 120, 8, "neutral-6", 4),
			R(124, 190, 200, 120, "neutral-4", 10),
			R(140, 206, 90, 8, "neutral-8", 4),
			R(140, 226, 150, 6, "neutral-6", 3),
			R(140, 240, 120, 6, "neutral-6", 3),
			R(140, 270, 60, 22, "neutral-6", 6),
			R(360, 190, 170, 100, "neutral-4", 10),
			R(376, 206, 90, 8, "neutral-8", 4),
			R(376, 262, 120, 6, "neutral-6", 3),
			R(550, 190, 66, 100, "neutral-4", 10),
			R(550, 310, 66, 20, "neutral-4", 6),
		].join("");

	const aim = [198, 146];
	const bim = [445, 240];
	const home = [70, 300];
	const moves = [
		[150, home, aim],
		[2400, aim, bim],
		[4500, bim, home],
	];
	const cursorPath = (t) => {
		let p = home;
		for (const [t0, from, to] of moves) {
			if (t >= t0) p = spring(t, t0, from, to);
			else break;
		}
		return p;
	};

	const zoomScene = (root) => {
		const loop = 6000;
		const zFrames = [
			[0, 1],
			[850, 1],
			[1650, 1.7],
			[4400, 1.7],
			[5300, 1],
			[6000, 1],
		];
		const cFrames = [
			[0, [320, 180]],
			[850, [320, 180]],
			[1650, [253, 180]],
			[2500, [253, 180]],
			[3200, [452, 254]],
			[4400, [452, 254]],
			[5300, [320, 180]],
			[6000, [320, 180]],
		];
		const lags = [16, 32, 48, 64, 80, 96, 112, 128];
		const ghosts = lags.map((_, i) => cursor(`gh${i}`)).join("");
		const world = D(
			"w",
			"sc-ab",
			"left:0;top:0;width:640px;height:360px;transform-origin:0 0",
			`${worldHtml()}${D("ba", "sc-ab", `left:${aim[0] - 48}px;top:${aim[1] - 16}px;width:96px;height:32px;border-radius:8px;background:var(--primary)`)}${D("tg", "sc-ab", `left:${bim[0] - 23}px;top:${bim[1] - 12}px;width:46px;height:24px;border-radius:12px;background:var(--neutral-8)`)}${D("tgo", "sc-ab", `left:${bim[0] - 23}px;top:${bim[1] - 12}px;width:46px;height:24px;border-radius:12px;background:var(--primary);opacity:0`)}${D("kn", "sc-ab", `left:${bim[0] - 20}px;top:${bim[1] - 9}px;width:18px;height:18px;border-radius:50%;background:var(--white)`)}${D("r1", "sc-ab sc-ring", `left:${aim[0]}px;top:${aim[1]}px;opacity:0`)}${D("r2", "sc-ab sc-ring", `left:${bim[0]}px;top:${bim[1]}px;opacity:0`)}${ghosts}${cursor("cur")}`,
		);
		const canvas = `${world}${D("cam", "sc-ab sc-cam", "left:520px;top:240px", big("person-standing", 44))}`;
		const mini = `<div class="sc-ab" style="left:12px;top:12px;width:224px;height:126px;overflow:hidden;border-radius:6px;background:var(--preview)"><div class="sc-ab sc-mini" style="left:0;top:0;width:640px;height:360px;transform:scale(0.35)">${worldHtml()}</div>${D("vp", "sc-ab", "left:0;top:0;border:2px solid var(--link);border-radius:4px")}${D("bm", "sc-ab", "border-radius:50%;background:var(--neutral-12);opacity:.85")}</div>`;
		const panel = `${mini}${R(12, 156, 70, 8, "neutral-8", 4)}${slider("zm", 188)}${R(12, 212, 90, 8, "neutral-8", 4)}${slider("sp", 244)}${R(12, 272, 224, 28, "secondary", 8)}`;
		const zoomBlock = (a, b, key) => D(key, "sc-ab", `left:${lanePos(a, loop) + 1}px;top:0;width:${lanePos(b - a, loop) - 2}px;height:28px;border-radius:4px;background:var(--track-zoom)`, `${R(10, 9, 36, 10, "white", 4, "opacity:.3")}`);
		root.innerHTML = frame({
			canvas,
			panel,
			rows: [
				{ icon: "video", lane: `${R(0, 0, LANE.w, 28, "track-shot", 4)}${R(10, 8, 90, 12, "white", 4, "opacity:.25")}${R(300, 8, 60, 12, "white", 4, "opacity:.18")}${R(620, 8, 110, 12, "white", 4, "opacity:.2")}` },
				{ icon: "maximize-2", lane: `${zoomBlock(850, 2500, "z1")}${zoomBlock(2500, 4700, "z2")}` },
				{ icon: "mouse-pointer-2", lane: [950, 3300].map((p) => R(lanePos(p, loop) - 3, 6, 6, 16, "track-input", 3)).join("") },
			],
		});
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const w = q("w");
		const cur = q("cur");
		const ghostEls = lags.map((_, i) => q(`gh${i}`));
		const vp = q("vp");
		const bm = q("bm");
		const clickAt = [
			[950, "r1"],
			[3300, "r2"],
		];
		const seek = (t) => {
			const z = track(t, zFrames);
			const [cx, cy] = track(t, cFrames);
			w.style.transform = `translate(${320 - cx * z}px,${180 - cy * z}px) scale(${z})`;
			const head = cursorPath(t);
			const down = Math.max(pulse(t, 950, 80), pulse(t, 3300, 80));
			cur.style.transformOrigin = "1.4px 1.4px";
			cur.style.transform = `translate(${head[0] - 1.4}px,${head[1] - 1.4}px) scale(${1 - 0.14 * down})`;
			ghostEls.forEach((g, i) => {
				const p = cursorPath(Math.max(0, t - lags[i]));
				const dist = Math.hypot(p[0] - head[0], p[1] - head[1]);
				g.style.transform = `translate(${p[0] - 1.4}px,${p[1] - 1.4}px)`;
				g.style.opacity = clamp(dist / 8) * 0.42 * (1 - i / 9);
			});
			clickAt.forEach(([tc, key]) => {
				const x = span(t, tc, tc + 450);
				const ring = q(key);
				ring.style.transform = `scale(${lerp(0.3, 2.4, 1 - (1 - x) ** 3)})`;
				ring.style.opacity = x > 0 && x < 1 ? 0.9 * (1 - x) : 0;
			});
			q("ba").style.transform = `scale(${1 - 0.08 * pulse(t, 950, 120)})`;
			const flip = ramp(t, 3300, 3450);
			q("tgo").style.opacity = flip;
			q("kn").style.transform = `translateX(${flip * 22}px)`;
			vp.style.left = `${(cx - 320 / z) * 0.35}px`;
			vp.style.top = `${(cy - 180 / z) * 0.35}px`;
			vp.style.width = `${(640 / z) * 0.35}px`;
			vp.style.height = `${(360 / z) * 0.35}px`;
			const d = (96 / z) * 0.35;
			bm.style.width = `${d}px`;
			bm.style.height = `${d}px`;
			bm.style.left = `${(cx - 320 / z + 568 / z) * 0.35 - d / 2}px`;
			bm.style.top = `${(cy - 180 / z + 288 / z) * 0.35 - d / 2}px`;
			setSlider(root, "zm", (z - 1) / 1.4);
			setSlider(root, "sp", 0.55);
			at(q("ph"), lanePos(t, loop), 0);
		};
		return { loop, seek };
	};

	const agents = (root) => {
		const loop = 6000;
		const names = ["Claude Code", "Codex", "Cursor"];
		const lineTops = [0, 1, 2, 3, 4, 5, 6].map((i) => 52 + i * 38);
		const chips = names
			.map((n, i) => D(`c${i}`, "sc-ab sc-chip", `left:${[40, 176, 284][i]}px;top:36px`, `${icon(["workflow", "wand-sparkles", "mouse-pointer-2"][i], "sm")}${n}`))
			.join("");
		const lines = lineTops.map((top, i) => D(`l${i}`, "sc-ab sc-ln", `top:${top}px`)).join("");
		const term = `<div class="sc-ab sc-term">${D("tb", "sc-ab sc-tbar", "")}${R(16, 12, 10, 10, "neutral-6", 5)}${R(34, 12, 10, 10, "neutral-6", 5)}${R(52, 12, 10, 10, "neutral-6", 5)}${lines}</div>`;
		const thumb = `<div class="sc-ab" style="left:0;top:0;width:640px;height:360px;transform:scale(0.397);transform-origin:0 0">${picA()}</div>`;
		const win = `<div class="sc-ab sc-win">${R(14, 16, 80, 10, "neutral-7", 5)}${R(14, 36, 254, 1, "border")}${D("card", "sc-ab sc-card", "", `${D("emp", "sc-ab sc-c", "inset:0;border:2px dashed var(--border-strong);border-radius:8px;color:var(--faint-foreground)", icon("film", "lg"))}${D("rec", "sc-ab", "inset:0;background:var(--preview-2);box-shadow:inset 0 0 0 3px var(--recording)", `<div class="sc-ab" style="left:14px;top:14px;display:flex;align-items:center;gap:8px;height:28px;padding:0 12px;border-radius:14px;background:var(--badge);color:var(--white);font-weight:600"><i style="width:10px;height:10px;border-radius:50%;background:var(--recording);display:block" data-k="dot"></i><span data-k="tm" class="tnum"></span></div>`)}${D("thm", "sc-ab", "inset:0", `${thumb}<div class="sc-ab" style="right:10px;bottom:10px;padding:0 8px;height:22px;border-radius:6px;background:var(--badge);color:var(--white);font-size:12px;line-height:22px" data-k="dur" class="tnum"></div>`)}${D("exp", "sc-ab", "left:0;right:0;bottom:0;height:34px;background:var(--badge)", `${R(12, 15, 230, 5, "neutral-7", 3)}${D("pf", "sc-ab", "left:12px;top:15px;width:0;height:5px;border-radius:3px;background:var(--primary)")}`)}${D("done", "sc-ab", "right:10px;top:10px;display:flex;align-items:center;gap:6px;height:26px;padding:0 10px;border-radius:13px;background:var(--success);color:var(--neutral-1);font-weight:600;font-size:12px", `${icon("check", "sm")}MP4`)}`)}${R(14, 218, 150, 10, "neutral-7", 5)}${R(14, 242, 254, 8, "neutral-5", 4)}${R(14, 262, 200, 8, "neutral-5", 4)}</div>`;
		root.innerHTML = `${chips}${term}${win}`;
		const q = (k) => root.querySelector(`[data-k="${k}"]`);
		const blocks = (n) => Array.from({ length: 8 }, (_, i) => `<i style="display:inline-block;width:16px;height:12px;margin-right:3px;border-radius:2px;background:var(--${i < n ? "link" : "neutral-7"})"></i>`).join("");
		const typed = (cmd, a, b, t) => cmd.slice(0, Math.floor(cmd.length * span(t, a, b) + 1e-6));
		const cmds = [
			["frameever record start --detach", 200, 1200],
			["frameever record stop", 2100, 2900],
			["frameever export demo.ever", 3500, 4400],
		];
		const seek = (t) => {
			const end = 1 - ramp(t, 5600, 5950);
			const active = t < 2000 ? 0 : t < 3400 ? 1 : 2;
			names.forEach((_, i) => {
				const w = i === active ? 1 : 0;
				const chip = q(`c${i}`);
				chip.style.background = `color-mix(in oklch, var(--primary) ${w * 100}%, var(--secondary))`;
				chip.style.color = w ? "var(--primary-foreground)" : "var(--muted-foreground)";
			});
			const timer = Math.floor((Math.min(t, 2900) - 1300) / 500);
			const stamp = `00:0${Math.max(0, timer)}`;
			const p = span(t, 4500, 5300);
			const filled = Math.floor(8 * p + 1e-6);
			const caret = Math.floor(t / 400) % 2 === 0 ? "▍" : " ";
			const typing = (i) => t >= cmds[i][1] && t < cmds[i][2];
			const cmdText = (i) => {
				const idle = t >= cmds[i][2] ? "" : typing(i) ? caret : "";
				return t >= cmds[i][1] ? `<b style="color:var(--link);font-weight:600">$</b> ${typed(cmds[i][0], cmds[i][1], cmds[i][2], t)}${idle}` : "";
			};
			const text = [
				cmdText(0) || (t < 200 ? `<b style="color:var(--link);font-weight:600">$</b> ${caret}` : ""),
				t >= 1300 ? `<span style="color:var(--recording)">●</span> <span style="color:var(--muted-foreground)">recording ${stamp}</span>` : "",
				cmdText(1),
				t >= 3000 ? `<span style="color:var(--success-text)">✓</span> saved demo.ever` : "",
				cmdText(2),
				t >= 4500 && t < 5350 ? `${blocks(filled)} ${Math.round(p * 100)}%` : t >= 5350 ? `${blocks(8)} 100%` : "",
				t >= 5350 ? `<span style="color:var(--success-text)">✓</span> demo.mp4` : "",
			];
			text.forEach((html, i) => {
				const line = q(`l${i}`);
				line.innerHTML = html;
				show(line, end);
			});
			const recOn = t >= 1300 && t < 3000;
			const saved = t >= 3000;
			show(q("rec"), recOn ? end : 0);
			show(q("dot"), Math.floor(t / 500) % 2 === 0 ? 1 : 0.35);
			q("tm").textContent = stamp;
			show(q("thm"), saved ? end : 0);
			q("dur").textContent = "00:03";
			show(q("exp"), t >= 4500 && t < 5350 ? end : 0);
			q("pf").style.width = `${p * 230}px`;
			show(q("done"), t >= 5350 ? end : 0);
		};
		return { loop, seek };
	};

	const scenes = [
		{ id: "compare", loop: 6000, make: compare },
		{ id: "blank", loop: 5000, make: blank },
		{ id: "keycaps", loop: 5000, make: keycaps },
		{ id: "zoom", loop: 6000, make: zoomScene },
		{ id: "agents", loop: 6000, make: agents },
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
