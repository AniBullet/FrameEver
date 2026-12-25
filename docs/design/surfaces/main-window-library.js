const { L, icon, doodle, pick, shell, onChange, tokens } = FE;

const KIND = {
	studio: {
		icon: "clapperboard",
		name: ["Studio", "工作室"],
		tab: ["Studio", "工作室"],
		hint: [
			"Saves to your computer and opens the editor when you stop. Choose recording quality in settings.",
			"保存到你的电脑，停止录制后打开编辑器。可在设置中选择录制画质。",
		],
	},
	instant: {
		icon: "zap",
		name: ["Instant", "即时"],
		tab: ["Instant", "即时"],
		hint: [
			"No rendering required — the video file is ready the moment you stop.",
			"无需渲染，停止录制时视频文件就已就绪。",
		],
	},
	screenshot: {
		icon: "image",
		name: ["Screenshot", "截图"],
		tab: ["Screenshots", "截图"],
		hint: ["Capture and annotate stills.", "截取静态画面并添加标注。"],
	},
};
const GROUP = {
	today: ["Today", "今天"],
	yesterday: ["Yesterday", "昨天"],
	week: ["This week", "本周"],
	oct: ["October 2026", "2026 年 10 月"],
};
const DAY = {
	today: ["Today", "今天"],
	yesterday: ["Yesterday", "昨天"],
	week: ["Monday", "周一"],
	oct: ["Oct 12", "10 月 12 日"],
};

const ITEMS = [
	{
		id: 1,
		name: "Product demo",
		kind: "studio",
		dur: "3:42",
		size: "612 MB",
		mb: 612,
		res: "2560 × 1440",
		fps: 60,
		group: "today",
		time: "10:12",
		art: 0,
		tracks: ["Camera, microphone", "摄像头、麦克风"],
		exports: [
			{
				file: "Product demo.mp4",
				size: "64 MB",
				time: ["Today 10:40", "今天 10:40"],
			},
			{
				file: "Product demo.gif",
				size: "21 MB",
				time: ["Today 10:44", "今天 10:44"],
				gone: true,
			},
		],
	},
	{
		id: 2,
		name: "Bug repro",
		kind: "instant",
		dur: "0:48",
		size: "38 MB",
		mb: 38,
		res: "1920 × 1080",
		fps: 30,
		group: "today",
		time: "09:30",
		art: 1,
		tracks: ["Microphone", "麦克风"],
		compressed: { size: "9.6 MB", saved: "75%" },
		exports: [],
	},
	{
		id: 3,
		name: "Settings page",
		kind: "screenshot",
		size: "1.2 MB",
		mb: 1.2,
		res: "1440 × 900",
		group: "today",
		time: "08:51",
		art: 2,
		exports: [],
	},
	{
		id: 4,
		name: "Onboarding walk",
		kind: "studio",
		dur: "7:05",
		size: "410 MB",
		mb: 410,
		res: "2560 × 1440",
		fps: 60,
		group: "yesterday",
		time: "16:20",
		art: 3,
		tracks: ["Camera, microphone", "摄像头、麦克风"],
		caption: [
			"Welcome! In the next few minutes I'll walk you through",
			"欢迎！接下来几分钟，我带你走一遍",
		],
		exports: [],
	},
	{
		id: 5,
		name: "Quick reply",
		kind: "instant",
		dur: "0:21",
		size: "16 MB",
		mb: 16,
		res: "1920 × 1080",
		fps: 30,
		group: "yesterday",
		time: "11:08",
		art: 4,
		tracks: ["Microphone", "麦克风"],
		exports: [
			{
				file: "Quick reply.mp4",
				size: "16 MB",
				time: ["Yesterday 11:09", "昨天 11:09"],
			},
		],
	},
	{
		id: 6,
		name: "Timeline glitch",
		kind: "screenshot",
		size: "860 KB",
		mb: 0.8,
		res: "1280 × 720",
		group: "yesterday",
		time: "10:02",
		art: 1,
		exports: [],
	},
	{
		id: 7,
		name: "Release notes",
		kind: "studio",
		dur: "2:10",
		size: "96 MB",
		mb: 96,
		res: "1920 × 1080",
		fps: 60,
		group: "week",
		time: "14:33",
		art: 2,
		tracks: ["Microphone", "麦克风"],
		exports: [
			{
				file: "Release notes.mp4",
				size: "31 MB",
				time: ["Monday 15:00", "周一 15:00"],
			},
		],
	},
	{
		id: 8,
		name: "Teleprompter take",
		kind: "studio",
		dur: "4:33",
		size: "208 MB",
		mb: 208,
		res: "1920 × 1080",
		fps: 30,
		group: "week",
		time: "09:47",
		art: 4,
		tracks: ["Camera, microphone", "摄像头、麦克风"],
		rebuilt: true,
		exports: [],
	},
	{
		id: 11,
		name: "Podcast intro",
		kind: "studio",
		audioOnly: true,
		dur: "12:30",
		size: "24 MB",
		mb: 24,
		res: "48 kHz",
		group: "week",
		time: "08:15",
		art: 0,
		wave: 3,
		tracks: ["Microphone, system audio", "麦克风、系统声音"],
		exports: [],
	},
	{
		id: 9,
		name: "Support clip",
		kind: "instant",
		dur: "1:02",
		size: "52 MB",
		mb: 52,
		res: "1920 × 1080",
		fps: 30,
		group: "oct",
		time: "13:05",
		art: 3,
		tracks: ["Microphone", "麦克风"],
		compressed: { size: "12 MB", saved: "77%" },
		compressedOnly: true,
		exports: [],
	},
	{
		id: 10,
		name: "Error dialog",
		kind: "screenshot",
		size: "540 KB",
		mb: 0.5,
		res: "960 × 600",
		group: "oct",
		time: "12:40",
		art: 0,
		exports: [],
	},
];

const art = (index) => {
	const scenes = [
		'<rect width="320" height="180" fill="#2B3A55"/><rect x="28" y="24" width="264" height="132" rx="6" fill="#F2F1EC"/><rect x="28" y="24" width="60" height="132" fill="#D9D6CB"/><rect x="100" y="40" width="120" height="10" rx="2" fill="#2B3A55"/><rect x="100" y="60" width="176" height="6" rx="2" fill="#A9A79C"/><rect x="100" y="74" width="150" height="6" rx="2" fill="#A9A79C"/><rect x="100" y="96" width="80" height="44" rx="4" fill="#E2725B"/><rect x="188" y="96" width="88" height="44" rx="4" fill="#3E7CB1"/>',
		'<rect width="320" height="180" fill="#1E1F24"/><rect x="0" y="0" width="320" height="22" fill="#2C2E36"/><circle cx="14" cy="11" r="4" fill="#E2725B"/><circle cx="28" cy="11" r="4" fill="#E0B04C"/><circle cx="42" cy="11" r="4" fill="#6FB98F"/><rect x="18" y="38" width="130" height="6" rx="2" fill="#6FB98F"/><rect x="34" y="54" width="180" height="6" rx="2" fill="#8FA7C9"/><rect x="34" y="70" width="110" height="6" rx="2" fill="#D9C27E"/><rect x="18" y="86" width="90" height="6" rx="2" fill="#6FB98F"/><rect x="34" y="102" width="210" height="6" rx="2" fill="#8FA7C9"/><rect x="34" y="118" width="150" height="6" rx="2" fill="#C98FA7"/>',
		'<rect width="320" height="180" fill="#E9E6DF"/><rect x="20" y="20" width="84" height="140" rx="6" fill="#FFFFFF"/><rect x="116" y="20" width="184" height="64" rx="6" fill="#FFFFFF"/><rect x="116" y="96" width="88" height="64" rx="6" fill="#4B7F6B"/><rect x="212" y="96" width="88" height="64" rx="6" fill="#D88C4A"/><rect x="32" y="34" width="60" height="8" rx="2" fill="#B7B3A8"/><rect x="32" y="52" width="48" height="8" rx="2" fill="#D3CFC4"/><rect x="32" y="70" width="56" height="8" rx="2" fill="#D3CFC4"/><rect x="130" y="36" width="120" height="10" rx="2" fill="#4B4A45"/><rect x="130" y="56" width="150" height="6" rx="2" fill="#C9C5BA"/>',
		'<rect width="320" height="180" fill="#3F5E5A"/><circle cx="238" cy="58" r="30" fill="#E8C468"/><path d="M0 180V120l70-44 62 40 56-30 132 70v24z" fill="#264D47"/><path d="M0 180v-30l96-30 88 26 136-16v50z" fill="#1A3531"/>',
		'<rect width="320" height="180" fill="#5B4B8A"/><rect x="42" y="34" width="236" height="112" rx="8" fill="#17171C"/><rect x="58" y="50" width="204" height="64" rx="4" fill="#2C2B3A"/><rect x="58" y="124" width="204" height="6" rx="3" fill="#3C3B4C"/><rect x="58" y="124" width="84" height="6" rx="3" fill="#F2F1EC"/><path d="M150 68l26 14-26 14z" fill="#F2F1EC"/>',
		'<rect width="320" height="180" fill="#2B3A55"/>',
	];
	return `<svg class="art" viewBox="0 0 320 180" preserveAspectRatio="xMidYMid meet" aria-hidden="true">${scenes[index]}</svg>`;
};
const captionGlyph = {
	minimize: '<svg viewBox="0 0 10 10"><path d="M0 5.5h10"/></svg>',
	maximize:
		'<svg viewBox="0 0 10 10"><rect x="0.5" y="0.5" width="9" height="9" rx="1"/></svg>',
	close: '<svg viewBox="0 0 10 10"><path d="m0.5 0.5 9 9m0-9-9 9"/></svg>',
};
const kbd = (...keys) =>
	keys.map((key) => `<span class="kbd">${key}</span>`).join("");
const statusFilters = [
	["exported", "Exported", "已导出", (i) => i.exports.length > 0],
	[
		"unexported",
		"Not exported",
		"未导出",
		(i) => i.kind !== "screenshot" && i.exports.length === 0,
	],
	[
		"compressed",
		"Has a compressed copy",
		"有压缩副本",
		(i) => Boolean(i.compressed),
	],
	[
		"compressedOnly",
		"Compressed copy only",
		"只剩压缩副本",
		(i) => Boolean(i.compressedOnly),
	],
];
const AGE = { today: 0, yesterday: 1, week: 4, oct: 43 };
const FOLDERS = [
	{ id: "launch", name: ["Launch", "发布"], members: [1, 7, 3, 11] },
	{ id: "support", name: ["Support", "支持"], members: [2, 9, 10, 6] },
	{ id: "tutorials", name: ["Tutorials", "教程"], members: [4, 8] },
];
const SMART = [
	{
		id: "recent",
		name: ["Last 7 days", "最近 7 天"],
		match: "all",
		rules: [{ field: "date", op: "last", value: "7" }],
	},
	{
		id: "to-export",
		name: ["To export this week", "本周待导出"],
		match: "all",
		rules: [
			{ field: "export", op: "is", value: "unexported" },
			{ field: "date", op: "last", value: "7" },
		],
	},
	{
		id: "large",
		name: ["Large files", "大文件"],
		match: "all",
		rules: [{ field: "size", op: "over", value: "500" }],
	},
	{
		id: "stale",
		name: ["Untouched for a month", "一个月没动"],
		match: "all",
		rules: [
			{ field: "export", op: "is", value: "unexported" },
			{ field: "date", op: "before", value: "30" },
		],
	},
];
const RULE_FIELDS = {
	kind: {
		name: ["Type", "类型"],
		ops: [
			["is", "is", "是"],
			["not", "is not", "不是"],
		],
		values: [
			["studio", "Studio", "工作室"],
			["instant", "Instant", "即时"],
			["screenshot", "Screenshot", "截图"],
			["audio", "Audio only", "仅音频"],
		],
	},
	date: {
		name: ["Date", "日期"],
		ops: [
			["last", "in the last", "最近"],
			["before", "older than", "早于"],
		],
		values: [
			["1", "1 day", "1 天"],
			["7", "7 days", "7 天"],
			["30", "30 days", "30 天"],
			["365", "1 year", "1 年"],
		],
	},
	export: {
		name: ["Export state", "导出状态"],
		ops: [
			["is", "is", "是"],
			["not", "is not", "不是"],
		],
		values: statusFilters.map(([id, en, zh]) => [id, en, zh]),
	},
	size: {
		name: ["Size", "大小"],
		ops: [
			["over", "is larger than", "大于"],
			["under", "is smaller than", "小于"],
		],
		values: [
			["100", "100 MB", "100 MB"],
			["500", "500 MB", "500 MB"],
			["1024", "1 GB", "1 GB"],
			["5120", "5 GB", "5 GB"],
		],
	},
	title: {
		name: ["Title", "标题"],
		ops: [
			["contains", "contains", "包含"],
			["lacks", "does not contain", "不包含"],
			["is", "is", "是"],
			["starts", "starts with", "开头是"],
		],
		values: null,
	},
};
const ruleMatches = (rule, item) => {
	switch (rule.field) {
		case "kind": {
			const kind = item.audioOnly ? "audio" : item.kind;
			return (kind === rule.value) === (rule.op === "is");
		}
		case "date": {
			const inside = AGE[item.group] < Number(rule.value);
			return rule.op === "last" ? inside : !inside;
		}
		case "export": {
			const test = statusFilters.find(([id]) => id === rule.value)?.[3];
			return Boolean(test?.(item)) === (rule.op === "is");
		}
		case "size": {
			const over = item.mb > Number(rule.value);
			return rule.op === "over" ? over : !over;
		}
		case "title": {
			const name = item.name.toLowerCase();
			const value = (rule.value ?? "").trim().toLowerCase();
			if (!value) return true;
			return {
				contains: name.includes(value),
				lacks: !name.includes(value),
				is: name === value,
				starts: name.startsWith(value),
			}[rule.op];
		}
		default:
			return true;
	}
};
const smartMatches = (smart, item) =>
	smart.rules.length === 0 ||
	(smart.match === "all"
		? smart.rules.every((rule) => ruleMatches(rule, item))
		: smart.rules.some((rule) => ruleMatches(rule, item)));
const wave = (seed) => {
	const bars = Array.from({ length: 44 }, (_, i) => {
		const h =
			18 +
			Math.abs(Math.sin(i * 0.61 + seed) * 46) +
			Math.abs(Math.sin(i * 1.7 + seed * 2) * 22);
		return `<rect x="${18 + i * 6.6}" y="${90 - h / 2}" width="3.6" height="${h}" rx="1.8"/>`;
	}).join("");
	return `<svg class="art wave" viewBox="0 0 320 180" preserveAspectRatio="xMidYMid meet" aria-hidden="true"><rect width="320" height="180" class="wave-bg"/><g class="wave-bars">${bars}</g></svg>`;
};
const seconds = (item) => {
	if (!item.dur) return 0;
	const [m, s] = item.dur.split(":").map(Number);
	return m * 60 + s;
};
const sorts = [
	{
		id: "date",
		name: ["Date", "日期"],
		first: -1,
		down: ["Newest first", "最新在前"],
		up: ["Oldest first", "最早在前"],
		order: (a, b) => b.id - a.id,
	},
	{
		id: "name",
		name: ["Name", "名称"],
		first: 1,
		down: ["Z to A", "Z 到 A"],
		up: ["A to Z", "A 到 Z"],
		order: (a, b) => a.name.localeCompare(b.name),
	},
	{
		id: "size",
		name: ["Size", "大小"],
		first: -1,
		down: ["Largest first", "最大在前"],
		up: ["Smallest first", "最小在前"],
		order: (a, b) => a.mb - b.mb,
	},
	{
		id: "duration",
		name: ["Duration", "时长"],
		first: -1,
		down: ["Longest first", "最长在前"],
		up: ["Shortest first", "最短在前"],
		order: (a, b) => seconds(a) - seconds(b),
	},
];
const sortBy = (id) => sorts.find((sort) => sort.id === id);
const columns = [
	["name", "Name", "名称"],
	[null, "Type", "类型"],
	["duration", "Duration", "时长"],
	["size", "Size", "大小"],
	["date", "Date", "日期"],
];
const defaults = () => ({
	expanded: false,
	mode: "studio",
	target: "display",
	view: "grid",
	type: "all",
	query: "",
	status: [],
	sort: "date",
	dir: -1,
	tile: 150,
	selected: [],
	anchor: null,
	preview: false,
	palette: null,
	dialog: null,
	gif: null,
	toast: null,
	menu: null,
	context: null,
	recording: false,
	items: ITEMS,
	unseen: 0,
	playing: false,
	looping: true,
	firstRun: false,
	firstLine: false,
	place: "all",
	pins: [1, 9],
	saving: [],
	folders: FOLDERS,
	smart: SMART,
	smartEditor: null,
	renaming: null,
	sideMenu: null,
	sideHidden: false,
	sideShown: false,
	narrow: false,
});

const SAVING_DELETE = ["Available once saved", "保存完成后可删除"];
const SAVING_OPEN = ["Available once saved", "保存完成后可用"];

class MainWindow {
	constructor(host, initial = {}, hooks = {}) {
		this.host = host;
		this.hooks = hooks;
		this.s = { ...defaults(), ...initial };
		this.drawn = new Set();
		host.addEventListener("click", (e) => this.click(e));
		host.addEventListener("dblclick", (e) => this.dblclick(e));
		host.addEventListener("contextmenu", (e) => this.contextMenu(e));
		host.addEventListener("keydown", (e) => this.key(e));
		host.addEventListener("input", (e) => this.input(e));
		host.addEventListener("change", (e) => {
			if (e.target.tagName === "SELECT") this.ruleChange(e);
		});
		host.addEventListener("focusout", (e) => {
			if (e.target.dataset?.keep === "rename") this.set({ renaming: null });
		});
		host.addEventListener("mousemove", (e) => this.scrub(e));
		this.render();
	}

	set(patch) {
		Object.assign(this.s, patch);
		this.render();
	}

	doodle(name, width, key = name) {
		const still = this.drawn.has(key);
		this.drawn.add(key);
		return doodle(name, { width, still });
	}

	inPlace(item, place = this.s.place) {
		if (place === "all") return true;
		if (place === "pinned") return this.s.pins.includes(item.id);
		const [kind, id] = place.split(":");
		if (kind === "f")
			return Boolean(
				this.s.folders.find((f) => f.id === id)?.members.includes(item.id),
			);
		const smart = this.s.smart.find((f) => f.id === id);
		return smart ? smartMatches(smart, item) : false;
	}

	visible() {
		const { items, type, query, status, sort, dir } = this.s;
		const needle = query.trim().toLowerCase();
		const filters = statusFilters.filter(([id]) => status.includes(id));
		const list = items.filter((item) => {
			if (!this.inPlace(item)) return false;
			if (type !== "all" && item.kind !== type) return false;
			if (
				needle &&
				!`${item.name} ${item.exports.map((x) => x.file).join(" ")}`
					.toLowerCase()
					.includes(needle)
			)
				return false;
			return filters.length === 0 || filters.some(([, , , test]) => test(item));
		});
		const { order } = sortBy(sort);
		return [...list].sort((a, b) => dir * order(a, b));
	}

	selectedItems() {
		return this.s.items.filter((item) => this.s.selected.includes(item.id));
	}

	titlebar() {
		const { expanded } = this.s;
		const shotTitle = {
			display: ["Screenshot this display", "截取这个显示器"],
			window: ["Screenshot this window", "截取这个窗口"],
			area: ["Screenshot an area", "截取区域"],
		}[this.s.target] ?? ["Take a screenshot", "截图"];
		return `<div class="titlebar"><span class="mark"></span><span>${expanded ? L("Library", "资源库") : "FrameEver"}</span><span class="spacer"></span>
			${expanded ? "" : `<button class="tb-icon" data-a="shot" title="${pick(...shotTitle)}" aria-label="${pick(...shotTitle)}">${icon("image", "sm")}</button><button class="tb-icon" title="${pick("Teleprompter", "提词器")}">${icon("scan-text", "sm")}</button><button class="tb-icon" title="${pick("Help & Tour", "帮助和引导")}">${icon("circle-question-mark", "sm")}</button>`}
			${expanded ? `<button class="tb-icon" data-a="settings" title="${pick("Settings", "设置")}">${icon("settings", "sm")}</button>` : ""}
			<button class="caption" title="${pick("Minimize", "最小化")}">${captionGlyph.minimize}</button>
			${expanded ? `<button class="caption" title="${pick("Maximize", "最大化")}">${captionGlyph.maximize}</button>` : ""}
			<button class="caption close" data-a="close" title="${expanded ? pick("Close", "关闭") : pick("Hide to tray", "隐藏到托盘")}">${captionGlyph.close}</button></div>`;
	}

	recording() {
		const { mode, target, items, unseen, firstRun } = this.s;
		const startLabel = L("Start recording", "开始录制");
		const targets = [
			["display", "monitor", "Display", "显示器"],
			["window", "app-window", "Window", "窗口"],
			["area", "scan", "Area", "区域"],
		];
		const screenless = {
			camera: ["webcam", "Camera", "摄像头", "Camera only", "仅摄像头"],
			audio: ["mic", "Audio", "音频", "Audio only", "仅音频"],
		};
		const screenlessTiles = Object.entries(screenless)
			.map(
				([id, [ic, en, zh, tipEn, tipZh]]) =>
					`<button class="${target === id ? "on" : ""}" data-a="target" data-v="${id}" title="${pick(tipEn, tipZh)}">${icon(ic, "sm")}${L(en, zh)}</button>`,
			)
			.join("");
		const inputTip = mode === "instant" ? pick("Show input: On", "显示操作：开") : pick("Record input: On", "记录操作输入：开");
		const foot = `<button class="btn ghost icon" data-a="settings" title="${pick("Settings", "设置")}">${icon("settings")}</button>${firstRun ? `<span class="grow first-hint">${L("Your recordings are here", "录好的内容都在这里")}<span class="hint-arrow">${this.doodle("UP_ARROW", 26)}</span></span>` : `<button class="sum" title="${mode === "instant" ? pick("Recording options: 1080p · Click highlight · Show input · 60 FPS · 3 s", "录制选项：1080p · 点击高亮 · 显示操作 · 60 帧/秒 · 3 秒") : pick("Recording options: Balanced · 60 FPS · 3 s", "录制选项：均衡 · 60 帧/秒 · 3 秒")}">${icon("sliders-horizontal")}${mode === "instant" ? `<span class="sum-state">${icon("mouse-pointer-2", "sm")}</span>` : ""}</button><button class="sum-input on" role="switch" aria-checked="true" title="${inputTip}" aria-label="${inputTip}">${icon("keyboard")}</button><span class="grow"></span>`}<button class="btn ghost" data-a="expand">${L("Library", "资源库")}${unseen ? `<span class="badge klein">${unseen}</span>` : ""}${icon("chevron-right")}</button>`;
		return `<div class="rec"><div class="rec-main">
			<div class="mode-row"><div class="seg block">${Object.entries(KIND)
				.filter(([id]) => id !== "screenshot")
				.map(
					([id, k]) =>
						`<button class="${mode === id ? "on" : ""}" data-a="mode" data-v="${id}">${icon(k.icon, "sm")}${L(...k.name)}<span class="mode-card"><b>${L(`${k.name[0]} mode`, `${k.name[1]}模式`)}</b><span>${L(...k.hint)}</span><span class="mode-link">${icon("settings", "sm")}${L("Quality settings", "画质设置")}</span></span></button>`,
				)
				.join(
					"",
				)}</div><button class="btn ghost icon" title="${pick("Recording mode info", "录制模式说明")}">${icon("info", "sm")}</button></div>
			<div class="targets">${targets.map(([id, ic, en, zh]) => `<button class="${target === id ? "on" : ""}" data-a="target" data-v="${id}">${id === "display" || id === "window" ? `<span class="choose">${icon("chevron-down", "sm")}</span>` : ""}${icon(ic, "lg")}${L(en, zh)}</button>`).join("")}<div class="stack">${screenlessTiles}</div></div>
			<div class="device ${target === "audio" ? "off" : ""}">${icon("webcam")}<span class="grow">${L("Camera", "摄像头")}</span><em>${target === "audio" ? L("Not recorded", "不录制") : L("No camera", "无摄像头")}</em>${icon("chevron-down", "sm")}</div>
			<div class="device">${icon("mic")}<span class="grow">${L("Microphone", "麦克风")}</span><em>${L("Default", "默认")}</em>${icon("chevron-down", "sm")}</div>
			<div class="device">${icon("volume-2")}<span class="grow">${L("System audio", "系统声音")}</span>${target === "audio" ? "" : `<button class="btn ghost sm" style="font-weight:400;color:var(--muted-foreground)" title="${pick("Window recordings keep only that app's sound", "录窗口时，只录它的声音")}">${L("Window sound", "窗口声音")}${icon("chevron-down", "sm")}</button>`}<button class="switch on" data-a="toggle"></button></div>
			<div class="start-row"><button class="btn primary tall" data-a="start">${FE.recordGlyph()}${startLabel}</button></div>
		</div><div class="rec-foot">${foot}</div></div>`;
	}

	toolbar() {
		const { type, query, status, sort, dir, view, menu, items } = this.s;
		const count = (kind) =>
			kind === "all"
				? items.length
				: items.filter((i) => i.kind === kind).length;
		const tabs = [
			["all", "All", "全部"],
			...Object.entries(KIND).map(([id, k]) => [id, ...k.tab]),
		];
		const statusMenu =
			menu === "status"
				? `<div class="menu">${statusFilters.map(([id, en, zh, test]) => `<button data-a="status" data-v="${id}"><span class="check ${status.includes(id) ? "on" : ""}">${icon("check", "sm")}</span><span class="grow">${L(en, zh)}</span><span class="tnum">${items.filter(test).length}</span></button>`).join("")}</div>`
				: "";
		const sorted = sortBy(sort);
		const directions = [
			[sorted.first, sorted.first === 1 ? sorted.up : sorted.down],
			[-sorted.first, sorted.first === 1 ? sorted.down : sorted.up],
		];
		const sortMenu =
			menu === "sort"
				? `<div class="menu">${sorts.map((s) => `<button data-a="sort" data-v="${s.id}"><span class="grow">${L(...s.name)}</span>${sort === s.id ? icon("check", "sm") : ""}</button>`).join("")}<hr>${directions.map(([value, label]) => `<button data-a="dir" data-v="${value}"><span class="grow">${L(...label)}</span>${dir === value ? icon("check", "sm") : ""}</button>`).join("")}</div>`
				: "";
		const importMenu =
			menu === "import"
				? `<div class="menu"><button data-a="import">${L("Import video", "导入视频")}</button><button data-a="import">${L("Import audio", "导入音频")}</button><button data-a="import">${L("Import image", "导入图片")}</button></div>`
				: "";
		const newMenu =
			menu === "new"
				? `<div class="menu"><button data-a="new-blank">${L("Blank project", "空白项目")}</button></div>`
				: "";
		const sideOpen = !this.s.sideHidden && (!this.s.narrow || this.s.sideShown);
		return `<div class="toolbar">
			<button class="btn ghost icon" data-a="toggle-side" title="${pick(sideOpen ? "Hide sidebar" : "Show sidebar", sideOpen ? "隐藏侧栏" : "显示侧栏")}  Ctrl+\\">${icon("panel-left")}</button>
			<div class="seg">${tabs.map(([id, en, zh]) => `<button class="${type === id ? "on" : ""}" data-a="type" data-v="${id}">${L(en, zh)} <em class="tnum">${count(id)}</em></button>`).join("")}</div>
			<div class="pop-anchor"><button class="btn ghost" data-a="menu" data-v="status">${icon("list-filter")}${L("Status", "状态")}${status.length ? `<span class="badge klein">${status.length}</span>` : ""}</button>${statusMenu}</div>
			<span class="spacer"></span>
			<label class="input">${icon("search")}<input data-keep="search" value="${query}" placeholder="${pick("Search", "搜索")}" data-ph-en="Search" data-ph-zh="搜索"></label>
			<div class="pop-anchor end"><button class="btn ghost icon" data-a="menu" data-v="new" title="${pick("New", "新建")}">${icon("plus")}</button>${newMenu}</div>
			<div class="pop-anchor end"><button class="btn ghost icon" data-a="menu" data-v="import" title="${pick("Import", "导入")}">${icon("import")}</button>${importMenu}</div>
			<div class="pop-anchor end"><button class="btn ghost icon" data-a="menu" data-v="sort" title="${pick("Sort", "排序")}">${icon(dir === 1 ? "arrow-up-wide-narrow" : "arrow-down-wide-narrow")}</button>${sortMenu}</div>
			<div class="seg"><button class="${view === "grid" ? "on" : ""}" data-a="view" data-v="grid" title="${pick("Grid", "网格")}  Ctrl+1">${icon("layout-grid", "sm")}</button><button class="${view === "list" ? "on" : ""}" data-a="view" data-v="list" title="${pick("List", "列表")}  Ctrl+2">${icon("list", "sm")}</button></div>
		</div>`;
	}

	filterRow() {
		const { status } = this.s;
		if (status.length === 0) return "";
		return `<div class="filters">${statusFilters
			.filter(([id]) => status.includes(id))
			.map(
				([id, en, zh]) =>
					`<button class="tag on" data-a="status" data-v="${id}">${L(en, zh)}${icon("x", "sm")}</button>`,
			)
			.join(
				"",
			)}<button class="clear" data-a="clear-filters">${L("Clear filters", "清除筛选")}</button></div>`;
	}

	cover(item) {
		if (item.audioOnly) return wave(item.wave ?? 1);
		if (item.caption)
			return `${art(item.art)}<span class="caption-band">${pick(...item.caption)}</span>`;
		return art(item.art);
	}

	anySaving() {
		return this.s.selected.some((id) => this.s.saving.includes(id));
	}

	deleteLock() {
		return this.anySaving()
			? `disabled title="${pick(...SAVING_DELETE)}"`
			: 'data-a="delete"';
	}

	openLock() {
		return this.anySaving() ? `disabled title="${pick(...SAVING_OPEN)}"` : "";
	}

	tile(item) {
		const on = this.s.selected.includes(item.id);
		const k = KIND[item.kind];
		const job = this.s.jobs?.[item.id];
		const saving = this.s.saving.includes(item.id);
		const pinned = this.s.pins.includes(item.id);
		return `<div class="tile ${on ? "on" : ""} ${item.fresh ? "fresh" : ""}" data-a="item" data-id="${item.id}" draggable="true">
			<span class="thumb">${this.cover(item)}<span class="corner tl">${icon(item.audioOnly ? "volume-2" : k.icon, "sm")}${this.compressedMark(item)}${pinned ? icon("flag", "sm") : ""}</span>${item.rebuilt ? `<span class="corner tr warn" title="${pick("Rebuilt from a damaged project file", "项目文件损坏，已重建")}">${icon("triangle-alert", "sm")}</span>` : item.exports.length ? `<span class="corner tr" title="${pick("Exported", "已导出")}">${icon("check", "sm")}</span>` : ""}${item.dur ? `<span class="corner br tnum">${item.dur}</span>` : ""}${item.kind === "screenshot" ? "" : '<span class="scrub"></span>'}${item.fresh ? `<span class="tick-mark">${this.doodle("TICK", 20, `tick-${item.id}`)}</span>` : ""}${saving ? '<span class="job-bar busy"><b></b></span>' : job === undefined ? "" : `<span class="job-bar"><b style="width:${job}%"></b></span>`}</span>
			<span class="name">${item.name}</span>
			<span class="meta tnum">${saving ? L(`${k.name[0]} · Saving…`, `${k.name[1]} · 正在保存…`) : job === undefined ? L(`${item.audioOnly ? "Audio" : k.name[0]} · ${item.size}`, `${item.audioOnly ? "音频" : k.name[1]} · ${item.size}`) : job === 0 ? L("Waiting", "等待中") : L(`Compressing… ${job}%`, `正在压缩… ${job}%`)}</span>
		</div>`;
	}

	compressedMark(item) {
		if (!item.compressed) return "";
		const label = pick(
			`Compressed −${item.compressed.saved}`,
			`已压缩 −${item.compressed.saved}`,
		);
		return `<span class="status-mark" title="${label}" aria-label="${label}">${icon("minimize", "sm")}</span>`;
	}

	row(item) {
		const k = KIND[item.kind];
		const job = this.s.jobs?.[item.id];
		const saving = this.s.saving.includes(item.id);
		return `<div class="table-row ${this.s.selected.includes(item.id) ? "on" : ""}" data-a="item" data-id="${item.id}"><span class="name">${icon(k.icon)}<span class="text">${item.name}</span>${this.compressedMark(item)}${item.exports.length ? `<span class="status-mark" title="${pick("Exported", "已导出")}">${icon("check", "sm")}</span>` : ""}</span><span class="dim">${saving ? L("Saving…", "正在保存…") : job === undefined ? L(...k.name) : job === 0 ? L("Waiting", "等待中") : L("Compressing…", "正在压缩…")}</span><span class="dim tnum">${item.dur ?? "—"}</span><span class="dim tnum">${job ? `${job}%` : item.size}</span><span class="dim tnum">${L(...DAY[item.group])}</span></div>`;
	}

	items() {
		const { view, sort, dir, items, query, status, type, firstLine } = this.s;
		const list = this.visible();
		if (items.length === 0)
			return `<div class="empty">${this.doodle("FRAME", 96)}<div>${L("Recordings you make appear here.", "你录制的内容会显示在这里。")}</div><button class="btn primary" data-a="start">${L("Start recording", "开始录制")}</button></div>`;
		if (list.length === 0 && (query || status.length || type !== "all"))
			return `<div class="empty">${this.doodle("LENS", 76)}<div>${L("No matching items", "没有匹配的条目")}</div><button class="btn" data-a="clear-filters">${L("Clear filters", "清除筛选")}</button></div>`;
		if (view === "list") {
			const head = columns
				.map(([id, en, zh]) =>
					id
						? `<button class="col ${sort === id ? "on" : ""}" data-a="column" data-v="${id}">${L(en, zh)}${sort === id ? icon(dir === 1 ? "chevron-up" : "chevron-down", "sm") : ""}</button>`
						: `<span>${L(en, zh)}</span>`,
				)
				.join("");
			return `<div class="table"><div class="table-head">${head}</div>${list.map((item) => this.row(item)).join("")}</div>`;
		}
		const line = firstLine
			? `<div class="first-line">${L("Your recordings stay on this computer.", "录制都留在这台电脑上。")}</div>`
			: "";
		if (sort !== "date")
			return `${line}<div class="group-title"></div><div class="grid">${list.map((item) => this.tile(item)).join("")}</div>`;
		const groups = Object.keys(GROUP);
		const leads = (item) =>
			this.s.place === "all" && this.s.pins.includes(item.id);
		const pinned = list.filter(leads);
		const rest = list.filter((item) => !leads(item));
		return (
			line +
			(pinned.length
				? `<div class="group-title">${L("Pinned", "已置顶")}</div><div class="grid">${pinned.map((item) => this.tile(item)).join("")}</div>`
				: "") +
			(dir === 1 ? groups.reverse() : groups)
				.filter((g) => rest.some((item) => item.group === g))
				.map(
					(g) =>
						`<div class="group-title">${L(...GROUP[g])}</div><div class="grid">${rest
							.filter((item) => item.group === g)
							.map((item) => this.tile(item))
							.join("")}</div>`,
				)
				.join("")
		);
	}

	statusBar() {
		const { tile, view, items } = this.s;
		const list = this.visible();
		const total = list.reduce((sum, item) => sum + item.mb, 0);
		const size =
			total >= 1000
				? `${(total / 1000).toFixed(1)} GB`
				: `${Math.round(total)} MB`;
		const pct = ((tile - 120) / 160) * 100;
		const slider =
			view === "grid" && items.length
				? `<div class="slider" data-a="tile" title="Ctrl + ${pick("scroll", "滚轮")}"><i></i><b style="width:${pct}%"></b><u style="left:${pct}%"></u></div>`
				: "";
		return `<div class="status-bar tnum"><span>${L(`${list.length} ${list.length === 1 ? "item" : "items"} · ${size}`, `${list.length} 项 · ${size}`)}</span><span class="spacer"></span>${slider}</div>`;
	}

	detail() {
		const chosen = this.selectedItems();
		if (chosen.length === 0) return "";
		return chosen.length > 1 ? this.batch(chosen) : this.single(chosen[0]);
	}

	single(item) {
		const k = KIND[item.kind];
		const video = item.kind !== "screenshot";
		const unedited = item.kind === "studio" && item.exports.length === 0;
		const primary = {
			studio: [
				["open", "Open in editor", "在编辑器中打开"],
				["export", "Export", "导出"],
			],
			screenshot: [
				["open", "Open in editor", "在编辑器中打开"],
				["copy", "Copy image", "复制图片"],
			],
			instant: [
				["export", "Export", "导出"],
				["edit", "Edit", "编辑"],
				["gif", "Save as GIF", "存为 GIF"],
			],
		}[item.kind];
		const meta = [
			L(...k.name),
			`${L(...DAY[item.group])} ${item.time}`,
			item.dur,
			item.size,
		]
			.filter(Boolean)
			.join(" · ");
		const info = [
			[
				["Resolution", "分辨率"],
				item.fps ? `${item.res} · ${item.fps} fps` : item.res,
			],
			item.tracks && [["Tracks", "轨道"], L(...item.tracks)],
		].filter(Boolean);
		const holders = this.s.folders.filter((f) => f.members.includes(item.id));
		const folderList = `<div><div class="subhead">${L("Folders", "文件夹")}</div><div class="chips">${holders.map((f) => `<span class="chip">${icon("folder", "sm")}${L(...f.name)}<button title="${pick("Remove from this folder", "移出此文件夹")}">${icon("x", "sm")}</button></span>`).join("")}<button class="chip add" data-a="folder-menu">${icon("plus", "sm")}${holders.length ? "" : L("Add to folder", "加入文件夹")}</button></div></div>`;
		const rebuilt = item.rebuilt
			? `<div class="rebuilt-note">${icon("triangle-alert", "sm")}<span class="grow"><b>${L("Rebuilt from a damaged project file", "项目文件损坏，已重建")}</b><small>${L("Its recording is intact. Edits saved in the old file may be missing; FrameEver kept a copy of it.", "录制内容完好。旧文件里保存的编辑可能丢失，帧刻留了一份副本。")}</small></span><button class="btn ghost sq" title="${pick("Show the copy in folder", "在文件夹中显示副本")}">${icon("folder-open", "sm")}</button></div>`
			: "";
		const details = `<div><div class="subhead">${L("Details", "详细信息")}</div><dl class="info tnum">${info.map(([label, val]) => `<dt>${L(...label)}</dt><dd>${val}</dd>`).join("")}</dl></div>`;
		const version =
			item.kind !== "instant"
				? ""
				: item.compressed
					? `<div><div class="subhead">${L("Version", "版本")}</div><div class="seg block"><button class="${item.compressedOnly ? "" : "on"}">${L("Original", "原始")} <em class="tnum">${item.size}</em></button><button class="${item.compressedOnly ? "on" : ""}">${L("Compressed", "压缩")} <em class="tnum">${item.compressed.size} · −${item.compressed.saved}</em></button></div></div>`
					: `<div class="version-row"><span class="grow"><b>${L("Compressed copy", "压缩副本")}</b><small>${L("Not made yet", "还没有")}</small></span><button class="btn">${L("Compress", "压缩")}</button></div>`;
		const exports = item.exports.length
			? `<div><div class="subhead">${L("Exports", "导出")}</div>${item.exports.map((x) => `<div class="export-row ${x.gone ? "gone" : ""}"><span class="grow"><b>${x.file}</b><small class="tnum">${x.gone ? L("Not found", "找不到") : L(`${x.time[0]} · ${x.size}`, `${x.time[1]} · ${x.size}`)}</small></span><span class="row-actions">${x.gone ? `<button class="btn ghost sq" title="${pick("Remove from list", "从列表移除")}">${icon("x", "sm")}</button>` : `<button class="btn ghost sq" title="${pick("Open in default app", "用默认应用打开")}">${icon("external-link", "sm")}</button><button class="btn ghost sq" title="${pick("Show in folder", "在文件夹中显示")}">${icon("folder-open", "sm")}</button><button class="btn ghost sq" title="${pick("Copy", "复制")}">${icon("copy", "sm")}</button><button class="btn ghost sq" title="${pick("Delete file (Recycle Bin, with Undo)", "删除文件（进回收站，可撤销）")}">${icon("trash", "sm")}</button>`}</span></div>`).join("")}</div>`
			: "";
		const saving = this.s.saving.includes(item.id);
		const tool = (name, en, zh, extra = "") =>
			extra === "del" && saving
				? `<button class="btn ghost icon del" disabled title="${pick(...SAVING_DELETE)}" aria-label="${pick(en, zh)}">${icon(name)}</button>`
				: `<button class="btn ghost icon ${extra}" title="${pick(en, zh)}" aria-label="${pick(en, zh)}" ${extra === "del" ? 'data-a="delete"' : ""}>${icon(name)}</button>`;
		return `<aside class="detail"><div class="detail-scroll">
			<div class="player">${this.s.playFailed ? `<div class="play-failed"><b>${L("Couldn't play this video", "无法播放此视频")}</b><span>${L("The file may be damaged. Try opening it in another player.", "文件可能已损坏。换个播放器打开试试。")}</span><button class="btn">${L("Try again", "再试一次")}</button></div>` : `<span class="thumb" data-a="preview">${this.cover(item)}${unedited ? `<span class="corner tl">${L("Unedited", "未编辑")}</span>` : ""}<span class="corner tr" title="${pick("Preview  Space", "预览  空格")}">${icon("maximize-2", "sm")}</span></span>`}${video ? `<div class="player-bar tnum"><button class="play-btn" data-a="play">${icon(this.s.playing ? "pause" : "play", "sm")}</button><div class="slider"><i></i><b style="width:24%"></b><u style="left:24%"></u></div><span>0:53 / ${item.dur}</span><button class="play-btn">${icon("volume-2", "sm")}</button></div>` : ""}</div>
			<div class="head"><input class="name-edit" value="${item.name}" aria-label="${pick("Name", "名称")}" ${saving ? this.openLock() : ""}><div class="meta tnum">${meta}</div></div>
			<div class="actions">${primary.map(([id, en, zh], i) => `<button class="btn ${i === 0 ? "primary" : ""}" ${id === "gif" ? 'data-a="gif"' : ""} ${saving && (id === "open" || id === "export") ? this.openLock() : ""}>${L(en, zh)}</button>`).join("")}</div>
			<div class="detail-tools">${tool("copy", "Copy file  Ctrl C", "复制文件  Ctrl C")}${tool("folder-open", "Show in folder", "在文件夹中显示")}${tool("external-link", "Open in default app", "用默认应用打开")}<span class="grow"></span>${tool("trash", "Delete…  Del", "删除…  Del", "del")}</div>
			${rebuilt}${version}${exports}${folderList}${details}
		</div></aside>`;
	}

	batch(chosen) {
		const total = chosen.reduce((sum, item) => sum + item.mb, 0);
		const kinds = Object.keys(KIND)
			.map((id) => [id, chosen.filter((i) => i.kind === id).length])
			.filter(([, n]) => n);
		const compressible = chosen.filter(
			(i) => i.kind === "instant" && !i.compressed,
		).length;
		return `<aside class="detail"><div class="detail-scroll">
			<div><div class="batch-title tnum">${L(`${chosen.length} selected`, `已选 ${chosen.length} 项`)}</div><div class="note" style="margin-top:2px">${total >= 1000 ? (total / 1000).toFixed(1) + " GB" : Math.round(total) + " MB"}</div></div>
			<dl class="info tnum">${kinds.map(([id, n]) => `<dt>${L(...KIND[id].name)}</dt><dd>${n}</dd>`).join("")}</dl>
			<div class="batch-actions">
				<button class="btn" ${compressible ? "" : "disabled"}>${icon("download")}${L(`Compress ${compressible}`, `压缩 ${compressible} 项`)}</button>
				<button class="btn">${icon("folder-open")}${L("Show in folder", "在文件夹中显示")}</button>
				<button class="btn">${icon("copy")}${L("Copy files", "复制文件")}</button>
				<button class="btn" ${this.deleteLock()}>${icon("trash")}${L("Delete…", "删除…")}</button>
				<button class="btn ghost" data-a="clear-selection">${L("Clear selection", "取消选择")}</button>
			</div>
		</div></aside>`;
	}

	sidebar() {
		const { place, items, pins, folders, smart, renaming, sideMenu } = this.s;
		const count = (p) => items.filter((item) => this.inPlace(item, p)).length;
		const row = (p, ic, label, extra = "") =>
			`<button class="side-row ${place === p ? "on" : ""}" data-a="place" data-v="${p}" ${extra}>${icon(ic, "sm")}<span class="grow">${label}</span><em class="tnum">${count(p)}</em></button>`;
		const folderRow = (f) =>
			renaming === f.id
				? `<label class="side-row editing">${icon("folder", "sm")}<input data-keep="rename" value="${pick(...f.name)}" aria-label="${pick("Folder name", "文件夹名称")}"></label>`
				: row(`f:${f.id}`, "folder", L(...f.name), `data-side="${f.id}"`);
		const menu =
			sideMenu &&
			`<div class="menu side-menu" style="top:${sideMenu.y}px"><button data-a="rename-folder" data-v="${sideMenu.id}">${L("Rename", "重命名")}</button>${sideMenu.smart ? `<button data-a="edit-smart" data-v="${sideMenu.id}">${L("Edit rules…", "编辑规则…")}</button>` : ""}<hr><button class="danger" data-a="delete-folder" data-v="${sideMenu.id}">${sideMenu.smart ? L("Delete smart folder", "删除智能文件夹") : L("Delete folder", "删除文件夹")}</button></div>`;
		return `<nav class="lib-side">
			${row("all", "layout-grid", L("All items", "全部"))}
			${pins.length ? row("pinned", "flag", L("Pinned", "已置顶")) : ""}
			<div class="side-head"><span class="grow">${L("Folders", "文件夹")}</span><button class="btn ghost sq" data-a="new-folder" title="${pick("New folder", "新建文件夹")}">${icon("plus", "sm")}</button></div>
			${folders.map(folderRow).join("")}
			${folders.length ? "" : `<div class="side-empty">${L("Drop items here to group them", "把条目拖到这里归类")}</div>`}
			<div class="side-head"><span class="grow">${L("Smart folders", "智能文件夹")}</span><button class="btn ghost sq" data-a="new-smart" title="${pick("New smart folder…", "新建智能文件夹…")}">${icon("plus", "sm")}</button></div>
			${smart.map((f) => row(`s:${f.id}`, "list-filter", L(...f.name), `data-side="${f.id}" data-smart="1"`)).join("")}
			${menu || ""}
		</nav>`;
	}

	placeTitle() {
		const { place, folders, smart } = this.s;
		if (place === "all") return "";
		const [kind, id] = place.split(":");
		const name =
			place === "pinned"
				? ["Pinned", "已置顶"]
				: (kind === "f" ? folders : smart).find((f) => f.id === id)?.name;
		if (!name) return "";
		const edit =
			kind === "s"
				? `<button class="btn ghost" data-a="edit-smart" data-v="${id}">${icon("sliders-horizontal", "sm")}${L("Edit rules", "编辑规则")}</button>`
				: "";
		return `<div class="place-title"><b>${L(...name)}</b>${kind === "s" ? `<span class="dim">${L("Updates by itself", "自动更新")}</span>` : ""}<span class="spacer"></span>${edit}</div>`;
	}

	library() {
		return `<div class="library">${this.toolbar()}${this.filterRow()}<div class="lib-body">${!this.s.sideHidden && (!this.s.narrow || this.s.sideShown) ? this.sidebar() : ""}<div class="lib-main">${this.placeTitle()}<div class="items" tabindex="-1" style="--tile:${this.s.tile}px">${this.items()}</div>${this.statusBar()}</div>${this.detail()}</div></div>`;
	}

	preview() {
		const item = this.selectedItems()[0];
		if (!this.s.preview || !item) return "";
		const k = KIND[item.kind];
		const video = item.kind !== "screenshot";
		const whole = this.s.whole;
		const top = `<div class="preview-top"><button class="btn ghost icon" data-a="step" data-v="-1" title="${pick("Previous item  PgUp", "上一个  PgUp")}">${icon("chevron-left")}</button><button class="btn ghost icon" data-a="step" data-v="1" title="${pick("Next item  PgDn", "下一个  PgDn")}">${icon("chevron-right")}</button><span class="grow"><b>${item.name}</b><span class="dim tnum">${L(...k.name)}${item.dur ? ` · ${item.dur}` : ""} · ${item.size}</span></span><button class="btn">${L("Open in editor", "在编辑器中打开")}</button><button class="btn ghost icon" title="${pick("Export", "导出")}">${icon("download")}</button><button class="btn ghost icon" title="${pick("Open in default app", "用默认应用打开")}">${icon("external-link")}</button><button class="btn ghost icon" title="${pick("Show in folder", "在文件夹中显示")}">${icon("folder-open")}</button><button class="btn ghost icon" data-a="close-preview" title="Esc">${icon("x")}</button></div>`;
		const frames = item.dur
			? item.dur
					.split(":")
					.map(Number)
					.reduce((total, part) => total * 60 + part, 0) * 30
			: 0;
		const size = video
			? pick("Actual size  Z", "原始大小  Z")
			: pick("Fit to window  Z", "适应窗口  Z");
		return `<div class="preview${whole ? " whole" : ""}">
			${whole ? "" : top}
			<div class="preview-media"><span class="thumb${video ? " filled" : ""}">${art(item.art)}</span></div>
			<div class="preview-foot tnum">${video ? `<button class="play-btn" data-a="play" title="${pick("Play, pause  Space", "播放、暂停  空格")}">${icon(this.s.playing ? "pause" : "play")}</button><span>0:53 · 1591 / ${frames}</span><div class="slider"><i></i><b style="width:24%"></b><u style="left:24%"></u></div><button class="play-btn" title="${pick("Mute  M", "静音  M")}">${icon("volume-2")}</button><div class="slider volume"><i></i><b style="width:70%"></b><u style="left:70%"></u></div><button class="play-btn${this.s.looping ? " on" : ""}" data-a="loop" title="${pick("Loop  R", "循环  R")}">${icon("repeat")}</button>` : `<span style="flex:1"></span>`}<button class="play-btn" title="${size}">${icon("scan")}</button><button class="play-btn" data-a="whole" title="F">${icon(whole ? "minimize" : "maximize")}</button></div></div>`;
	}

	commands() {
		const { expanded, recording, items, view } = this.s;
		if (recording) {
			return [
				{
					group: ["Recording", "录制"],
					rows: [
						{ icon: "square", label: ["Stop recording", "停止录制"] },
						{ icon: "pause", label: ["Pause", "暂停"] },
						{ icon: "rotate-ccw", label: ["Restart", "重新开始"] },
					],
				},
			];
		}
		const commands = [
			{ icon: "circle", label: ["Start recording", "开始录制"] },
			{ icon: "image", label: ["Take screenshot", "截图"] },
			expanded
				? {
						icon: "circle",
						label: ["Show recording window", "显示录制窗口"],
						keys: ["Ctrl", "L"],
						act: "show-main",
					}
				: {
						icon: "chevron-right",
						label: ["Show library", "显示资源库"],
						keys: ["Ctrl", "L"],
						act: "expand",
					},
			...(expanded
				? [
						{ icon: "download", label: ["Export…", "导出…"] },
						{
							icon: "layout-grid",
							label: ["Grid view", "网格视图"],
							keys: ["Ctrl", "1"],
							act: "grid",
						},
						{
							icon: "list",
							label: ["List view", "列表视图"],
							keys: ["Ctrl", "2"],
							act: "list",
						},
						{ icon: "refresh-cw", label: ["Refresh library", "刷新资源库"] },
					]
				: []),
			{ icon: "folder-open", label: ["Open storage folder", "打开存储文件夹"] },
			{ icon: "settings", label: ["Open settings", "打开设置"] },
		];
		const settings = [
			{
				icon: "sliders-horizontal",
				label: ["Recording quality", "录制画质"],
				sub: ["Recording", "录制"],
			},
			{
				icon: "sliders-horizontal",
				label: ["Open library after recording", "录完打开资源库"],
				sub: ["General", "通用"],
			},
			{
				icon: "keyboard",
				label: ["Shortcuts", "快捷键"],
				sub: ["Shortcuts", "快捷键"],
			},
			{
				icon: "folder",
				label: ["Storage folder", "存储文件夹"],
				sub: ["General", "通用"],
			},
			{
				icon: "folder",
				label: ["Export folder", "导出文件夹"],
				sub: ["General", "通用"],
			},
			{ icon: "type", label: ["Language", "语言"], sub: ["General", "通用"] },
		];
		const projects = items.slice(0, 6).map((item) => ({
			icon: KIND[item.kind].icon,
			label: [item.name, item.name],
			sub: KIND[item.kind].name,
			project: item.id,
		}));
		return { commands, settings, projects, view };
	}

	paletteRows() {
		const { palette, recording } = this.s;
		const data = this.commands();
		if (recording) return data;
		const q = palette.q.trim().toLowerCase();
		const match = (row) =>
			!q || row.label[0].toLowerCase().includes(q) || row.label[1].includes(q);
		const scope = palette.scope;
		if (!q && !scope) {
			return [
				{
					group: ["Recent commands", "最近的命令"],
					rows: data.commands.slice(0, 3),
				},
				{
					group: ["Recent projects", "最近的项目"],
					rows: data.projects.slice(0, 3),
				},
			];
		}
		const groups = [
			{
				key: "command",
				group: ["Commands", "命令"],
				rows: data.commands.filter(match),
			},
			{
				key: "project",
				group: ["Projects", "项目"],
				rows: data.projects.filter(match),
			},
			{
				key: "setting",
				group: ["Settings", "设置"],
				rows: data.settings.filter(match),
			},
		];
		return groups.filter((g) => (!scope || g.key === scope) && g.rows.length);
	}

	palette() {
		const { palette, recording } = this.s;
		if (!palette) return "";
		const groups = this.paletteRows();
		const flat = groups.flatMap((g) => g.rows);
		const index = Math.min(palette.index, Math.max(0, flat.length - 1));
		let n = -1;
		const list = groups
			.map(
				(g) =>
					`<div class="palette-group">${L(...g.group)}</div>${g.rows
						.map((row) => {
							n += 1;
							return `<button class="palette-item ${n === index ? "on" : ""}" data-a="palette-run" data-v="${n}">${icon(row.icon)}<span class="grow">${L(...row.label)}${row.sub ? `<span class="sub">${L(...row.sub)}</span>` : ""}</span>${row.keys ? kbd(...row.keys) : ""}</button>`;
						})
						.join("")}`,
			)
			.join("");
		const scopeName = {
			command: ["Commands", "命令"],
			project: ["Projects", "项目"],
			setting: ["Settings", "设置"],
		}[palette.scope];
		const selected = flat[index];
		const hints = selected?.project
			? `<span>${kbd("Enter")}${L("Open", "打开")}</span><span>${kbd("Shift", "Enter")}${L("Show in library", "在资源库中显示")}</span>`
			: `<span>${kbd("Enter")}${L("Run", "执行")}</span>`;
		const prefixes =
			palette.q || palette.scope || recording
				? ""
				: `<span style="margin-left:auto">${kbd(">")}${L("Commands", "命令")}</span><span>${kbd("@")}${L("Projects", "项目")}</span><span>${kbd("$")}${L("Settings", "设置")}</span>`;
		return `<div class="scrim" data-a="palette-close"></div><div class="palette ${palette.fresh ? "opening" : ""}"><div class="palette-input">${icon("search")}${scopeName ? `<span class="tag on">${L(...scopeName)}</span>` : ""}<input data-keep="palette" value="${palette.q}" placeholder="${pick("Search commands, projects and settings", "搜索命令、项目和设置")}" data-ph-en="Search commands, projects and settings" data-ph-zh="搜索命令、项目和设置"></div><div class="palette-list">${list || `<div class="palette-empty">${L("No results", "没有结果")}</div>`}</div><div class="palette-foot">${flat.length ? hints : ""}${prefixes}</div></div>`;
	}

	smartDialog() {
		const draft = this.s.smartEditor;
		const preview = { ...draft, rules: draft.rules };
		const matching = this.s.items.filter((item) =>
			smartMatches(preview, item),
		).length;
		const option = (value, [id, en, zh]) =>
			`<option value="${id}" ${value === id ? "selected" : ""}>${pick(en, zh)}</option>`;
		const rows = draft.rules
			.map((rule, i) => {
				const field = RULE_FIELDS[rule.field];
				const value = field.values
					? `<select class="select" data-rule="${i}" data-part="value">${field.values.map((v) => option(rule.value, v)).join("")}</select>`
					: `<input class="text-input" data-rule="${i}" data-part="value" data-keep="rule-${i}" value="${rule.value ?? ""}" placeholder="${pick("Text", "文字")}">`;
				return `<div class="rule-row"><select class="select" data-rule="${i}" data-part="field">${Object.entries(
					RULE_FIELDS,
				)
					.map(([id, f]) => option(rule.field, [id, ...f.name]))
					.join(
						"",
					)}</select><select class="select" data-rule="${i}" data-part="op">${field.ops.map((o) => option(rule.op, o)).join("")}</select>${value}<button class="btn ghost sq" data-a="rule-remove" data-v="${i}" title="${pick("Remove rule", "删除规则")}">${icon("minus", "sm")}</button></div>`;
			})
			.join("");
		return `<div class="scrim center"><div class="dialog smart-dialog">
			<h3>${draft.id ? L("Edit smart folder", "编辑智能文件夹") : L("New smart folder", "新建智能文件夹")}</h3>
			<label class="field-row"><span>${L("Name", "名称")}</span><input class="text-input" data-keep="smart-name" data-part="name" value="${draft.name}"></label>
			<div class="match-row">${L("Items that match", "符合")}<div class="seg"><button class="${draft.match === "all" ? "on" : ""}" data-a="smart-match" data-v="all">${L("all", "全部")}</button><button class="${draft.match === "any" ? "on" : ""}" data-a="smart-match" data-v="any">${L("any", "任一")}</button></div>${L("of these rules", "规则的条目")}</div>
			<div class="rules">${rows}</div>
			<button class="btn ghost" data-a="rule-add">${icon("plus", "sm")}${L("Add rule", "添加规则")}</button>
			<div class="actions"><span class="grow dim tnum">${L(`${matching} ${matching === 1 ? "item matches" : "items match"} now`, `现在有 ${matching} 项符合`)}</span><button class="btn" data-a="smart-cancel">${L("Cancel", "取消")}</button><button class="btn primary" data-a="smart-save" ${draft.name.trim() ? "" : "disabled"}>${L("Save", "保存")}</button></div>
		</div></div>`;
	}

	dialog() {
		const { dialog, gif } = this.s;
		if (this.s.smartEditor) return this.smartDialog();
		const items = this.selectedItems();
		if (gif && items[0])
			return `<div class="scrim center">${gifDialog(items[0], gif, true)}</div>`;
		if (!dialog) return "";
		const one = items.length === 1 ? items[0] : null;
		return `<div class="scrim center">${deleteDialog(one, items.length, dialog.choice ?? 0, true)}</div>`;
	}

	toast() {
		const { toast } = this.s;
		if (!toast) return "";
		const buttons =
			toast.buttons ??
			`<button class="btn ghost" data-a="undo">${L("Undo", "撤销")}</button>`;
		return `<div class="win-toast toast"><span class="grow">${toast.text ?? toast}</span>${buttons}</div>`;
	}

	contextOverlay() {
		const { context } = this.s;
		if (!context) return "";
		const style = `left:${context.x}px;top:${context.y}px`;
		if (context.blank) {
			return `<div class="menu context" style="${style}"><button><span class="grow">${L("Sort by", "排序方式")}</span>${icon("chevron-right", "sm")}</button><button><span class="grow">${L("View", "视图")}</span>${icon("chevron-right", "sm")}</button><button>${L("Refresh", "刷新")}</button><hr><button>${L("Open storage folder", "打开存储文件夹")}</button></div>`;
		}
		const many = this.s.selected.length > 1;
		if (context.folders) {
			const chosen = this.s.selected;
			return `<div class="menu context" style="${style}"><div class="menu-title">${L("Add to folder", "加入文件夹")}</div>${this.s.folders.map((f) => `<button data-a="toggle-member" data-v="${f.id}"><span class="check ${chosen.every((id) => f.members.includes(id)) ? "on" : ""}">${icon("check", "sm")}</span><span class="grow">${L(...f.name)}</span></button>`).join("")}<hr><button data-a="new-folder">${L("New folder…", "新建文件夹…")}</button></div>`;
		}
		const pinned = this.s.selected.every((id) => this.s.pins.includes(id));
		const [kind, id] = this.s.place.split(":");
		const inFolder =
			kind === "f" ? this.s.folders.find((f) => f.id === id) : null;
		const organize = `<button data-a="pin"><span class="grow">${pinned ? L("Unpin", "取消置顶") : L("Pin", "置顶")}</span></button><button data-a="folder-menu"><span class="grow">${L("Add to folder", "加入文件夹")}</span>${icon("chevron-right", "sm")}</button>${inFolder ? `<button data-a="remove-member" data-v="${inFolder.id}">${L(`Remove from ${inFolder.name[0]}`, `移出“${inFolder.name[1]}”`)}</button>` : ""}<hr>`;
		if (many)
			return `<div class="menu context" style="${style}">${organize}<button>${L("Compress", "压缩")}</button><button>${L("Copy files", "复制文件")}</button><button>${L("Show in folder", "在文件夹中显示")}</button><hr><button class="danger" ${this.deleteLock()}>${L("Delete…", "删除…")}</button></div>`;
		return `<div class="menu context" style="${style}"><button ${this.openLock()}><span class="grow">${L("Open", "打开")}</span>${kbd("Enter")}</button>${this.selectedItems()[0]?.kind === "instant" ? `<button>${L("Edit in editor", "在编辑器中剪辑")}</button>` : ""}<button data-a="preview"><span class="grow">${L("Preview", "预览")}</span>${kbd("Space")}</button><hr>${organize}<button ${this.openLock()}>${L("Export…", "导出…")}</button><button>${L("Compress", "压缩")}</button>${this.selectedItems()[0]?.kind === "instant" ? `<button data-a="gif">${L("Save as GIF…", "存为 GIF…")}</button>` : ""}<hr><button ${this.openLock()}><span class="grow">${L("Rename", "重命名")}</span>${kbd("F2")}</button><button><span class="grow">${L("Copy file", "复制文件")}</span>${kbd("Ctrl", "C")}</button><button>${L("Show in folder", "在文件夹中显示")}</button><hr><button class="danger" ${this.deleteLock()}><span class="grow">${L("Delete…", "删除…")}</span>${kbd("Del")}</button></div>`;
	}

	render() {
		const { expanded } = this.s;
		const keep = document.activeElement?.dataset?.keep;
		const had = this.host.contains(document.activeElement);
		const scroll = this.host.querySelector(".items")?.scrollTop ?? 0;
		this.host.innerHTML = `<div class="win ${expanded ? "expanded" : ""} ${this.s.narrow ? "narrow" : ""}" tabindex="0">${this.titlebar()}<div class="win-body">${expanded ? this.library() : this.recording()}</div>${this.preview()}${this.palette()}${this.dialog()}${this.toast()}${this.contextOverlay()}</div>`;
		if (this.s.palette) this.s.palette.fresh = false;
		const items = this.host.querySelector(".items");
		if (items) items.scrollTop = scroll;
		if (keep) {
			const input = this.host.querySelector(`[data-keep="${keep}"]`);
			input?.focus();
			input?.setSelectionRange(input.value.length, input.value.length);
		} else if (had && this.s.palette) {
			this.host.querySelector('[data-keep="palette"]')?.focus();
		} else if (had) {
			this.host.querySelector(".win")?.focus();
		}
	}

	openLibrary(select) {
		this.set({ unseen: 0, firstRun: false, palette: null });
		this.hooks.openLibrary?.(select);
	}

	showMain() {
		this.set({ palette: null });
		this.hooks.showMain?.();
	}

	choose(id, event) {
		const list = this.visible().map((item) => item.id);
		const { selected, anchor } = this.s;
		if (event?.shiftKey && anchor !== null) {
			const [a, b] = [list.indexOf(anchor), list.indexOf(id)].sort(
				(x, y) => x - y,
			);
			this.set({ selected: list.slice(a, b + 1), context: null, menu: null });
		} else if (event?.ctrlKey) {
			this.set({
				selected: selected.includes(id)
					? selected.filter((x) => x !== id)
					: [...selected, id],
				anchor: id,
				context: null,
				menu: null,
			});
		} else {
			this.set({
				selected: [id],
				anchor: id,
				context: null,
				menu: null,
				playing: false,
			});
		}
	}

	step(by) {
		const list = this.visible().map((item) => item.id);
		if (list.length === 0) return;
		const at = list.indexOf(this.s.selected[this.s.selected.length - 1]);
		const next =
			list[Math.max(0, Math.min(list.length - 1, at + by))] ?? list[0];
		this.set({ selected: [next], anchor: next });
		this.host
			.querySelector(".tile.on, .table-row.on")
			?.scrollIntoView({ block: "nearest" });
	}

	saveGif() {
		const item = this.selectedItems()[0];
		const { size } = gifStats(item, this.s.gif);
		const file = `${item.name}.gif`;
		this.set({
			items: this.s.items.map((other) =>
				other === item
					? {
							...item,
							exports: [
								...item.exports,
								{ file, size, time: ["Just now", "刚刚"] },
							],
						}
					: other,
			),
			gif: null,
			toast: {
				text: L(`Saved ${file}`, `已保存 ${file}`),
				buttons: `<button class="btn ghost">${L("Copy", "复制")}</button><button class="btn ghost">${L("Show in folder", "在文件夹中显示")}</button>`,
			},
		});
		clearTimeout(this.toastTimer);
		this.toastTimer = setTimeout(() => this.set({ toast: null }), 8000);
	}

	remove() {
		const gone = this.selectedItems();
		const first = gone[0];
		const text =
			gone.length === 1
				? L(`Deleted “${first.name}”`, `已删除“${first.name}”`)
				: L(`Deleted ${gone.length} items`, `已删除 ${gone.length} 项`);
		this.backup = this.s.items;
		this.set({
			items: this.s.items.filter((item) => !gone.includes(item)),
			selected: [],
			dialog: null,
			toast: text,
			context: null,
		});
		clearTimeout(this.toastTimer);
		this.toastTimer = setTimeout(() => this.set({ toast: null }), 8000);
	}

	click(e) {
		const el = e.target.closest("[data-a]");
		const a = el?.dataset.a;
		const v = el?.dataset.v;
		const close = { context: null };
		if (this.s.menu && a !== "menu" && a !== "status" && a !== "sort")
			close.menu = null;
		if (
			this.s.sideMenu &&
			a !== "rename-folder" &&
			a !== "edit-smart" &&
			a !== "delete-folder"
		)
			close.sideMenu = null;
		switch (a) {
			case "toggle-side":
				return this.s.narrow
					? this.set({ sideShown: !this.s.sideShown, ...close })
					: this.set({ sideHidden: !this.s.sideHidden, ...close });
			case "place":
				return this.set({ place: v, selected: [], ...close });
			case "new-folder": {
				const id = `folder-${this.s.folders.length + 1}`;
				const folder = {
					id,
					name: ["Untitled folder", "未命名文件夹"],
					members: this.s.context ? [...this.s.selected] : [],
				};
				return this.set({
					folders: [...this.s.folders, folder],
					renaming: id,
					place: `f:${id}`,
					...close,
				});
			}
			case "rename-folder":
				return this.set({ renaming: v, sideMenu: null });
			case "delete-folder":
				return this.set({
					folders: this.s.folders.filter((f) => f.id !== v),
					smart: this.s.smart.filter((f) => f.id !== v),
					place: "all",
					sideMenu: null,
					toast: {
						text: pick(
							"Folder deleted. Its items stay in the library.",
							"已删除文件夹，里面的条目仍在资源库中。",
						),
					},
				});
			case "new-smart":
				return this.set({
					smartEditor: {
						name: pick("Untitled smart folder", "未命名智能文件夹"),
						match: "all",
						rules: [{ field: "date", op: "last", value: "7" }],
					},
					...close,
				});
			case "edit-smart": {
				const smart = this.s.smart.find((f) => f.id === v);
				return this.set({
					smartEditor: {
						id: smart.id,
						name: pick(...smart.name),
						match: smart.match,
						rules: smart.rules.map((rule) => ({ ...rule })),
					},
					sideMenu: null,
					...close,
				});
			}
			case "smart-match":
				return this.set({ smartEditor: { ...this.s.smartEditor, match: v } });
			case "rule-add":
				return this.set({
					smartEditor: {
						...this.s.smartEditor,
						rules: [
							...this.s.smartEditor.rules,
							{ field: "kind", op: "is", value: "studio" },
						],
					},
				});
			case "rule-remove":
				return this.set({
					smartEditor: {
						...this.s.smartEditor,
						rules: this.s.smartEditor.rules.filter((_, i) => i !== Number(v)),
					},
				});
			case "smart-cancel":
				return this.set({ smartEditor: null });
			case "smart-save": {
				const draft = this.s.smartEditor;
				const id = draft.id ?? `smart-${this.s.smart.length + 1}`;
				const saved = {
					id,
					name: [draft.name, draft.name],
					match: draft.match,
					rules: draft.rules,
				};
				const smart = draft.id
					? this.s.smart.map((f) => (f.id === id ? saved : f))
					: [...this.s.smart, saved];
				return this.set({ smart, smartEditor: null, place: `s:${id}` });
			}
			case "pin": {
				const { selected, pins } = this.s;
				const all = selected.every((id) => pins.includes(id));
				return this.set({
					pins: all
						? pins.filter((id) => !selected.includes(id))
						: [...new Set([...pins, ...selected])],
					...close,
				});
			}
			case "folder-menu":
				return this.set({
					context: { ...(this.s.context ?? { x: 640, y: 240 }), folders: true },
				});
			case "toggle-member": {
				const { selected } = this.s;
				return this.set({
					folders: this.s.folders.map((f) => {
						if (f.id !== v) return f;
						const all = selected.every((id) => f.members.includes(id));
						return {
							...f,
							members: all
								? f.members.filter((id) => !selected.includes(id))
								: [...new Set([...f.members, ...selected])],
						};
					}),
					context: null,
				});
			}
			case "remove-member":
				return this.set({
					folders: this.s.folders.map((f) =>
						f.id === v
							? {
									...f,
									members: f.members.filter(
										(id) => !this.s.selected.includes(id),
									),
								}
							: f,
					),
					...close,
				});
			case "mode":
				return this.set({ mode: v, ...close });
			case "target":
				return this.set({ target: v, ...close });
			case "toggle":
				el.classList.toggle("on");
				return;
			case "expand":
				return this.openLibrary();
			case "show-main":
				return this.showMain();
			case "close":
				return this.hooks.close?.();
			case "type":
				return this.set({ type: v, ...close });
			case "view":
				return this.set({ view: v, ...close });
			case "menu":
				return this.set({ menu: this.s.menu === v ? null : v, context: null });
			case "new-blank":
				return this.set({
					items: [blank, ...this.s.items.filter((item) => item.id !== blank.id)],
					selected: [blank.id],
					anchor: blank.id,
					menu: null,
				});
			case "status": {
				const { status } = this.s;
				return this.set({
					status: status.includes(v)
						? status.filter((x) => x !== v)
						: [...status, v],
				});
			}
			case "sort":
				return this.set({ sort: v, dir: sortBy(v).first, menu: null });
			case "dir":
				return this.set({ dir: Number(v), menu: null });
			case "column":
				return this.set({
					sort: v,
					dir: this.s.sort === v ? -this.s.dir : sortBy(v).first,
					...close,
				});
			case "clear-filters":
				return this.set({ status: [], query: "", type: "all", ...close });
			case "clear-selection":
				return this.set({ selected: [], ...close });
			case "item":
				return this.choose(Number(el.dataset.id), e);
			case "preview":
				return this.set({ preview: true, ...close });
			case "close-preview":
				return this.set({ preview: false, whole: false });
			case "whole":
				return this.set({ whole: !this.s.whole });
			case "step":
				return this.step(Number(v));
			case "play":
				return this.set({ playing: !this.s.playing });
			case "loop":
				return this.set({ looping: !this.s.looping });
			case "delete":
				return this.set({ dialog: { choice: 0 }, ...close });
			case "dialog-choice":
				return this.set({ dialog: { choice: Number(v) } });
			case "dialog-cancel":
				return this.set({ dialog: null });
			case "dialog-confirm":
				return this.remove();
			case "gif":
				return this.set({
					gif: { a: 20, b: 60, size: 1, quality: 2 },
					...close,
				});
			case "gif-range": {
				const box = el.getBoundingClientRect();
				const at = Math.round(
					Math.min(1, Math.max(0, (e.clientX - box.left) / box.width)) * 100,
				);
				const { gif } = this.s;
				const start = Math.abs(at - gif.a) <= Math.abs(at - gif.b);
				return this.set({
					gif: start
						? { ...gif, a: Math.min(at, gif.b - 2) }
						: { ...gif, b: Math.max(at, gif.a + 2) },
				});
			}
			case "gif-size":
				return this.set({ gif: { ...this.s.gif, size: Number(v) } });
			case "gif-quality":
				return this.set({ gif: { ...this.s.gif, quality: Number(v) } });
			case "gif-cancel":
				return this.set({ gif: null });
			case "gif-confirm":
				return this.saveGif();
			case "undo":
				return this.set({ items: this.backup, toast: null });
			case "palette-close":
				return this.set({ palette: null });
			case "palette-run":
				return this.run(Number(v), e);
			case "tile": {
				const box = el.getBoundingClientRect();
				const ratio = (e.clientX - box.left) / box.width;
				return this.set({
					tile: Math.round(120 + Math.min(1, Math.max(0, ratio)) * 160),
				});
			}
			default:
				if (e.target.closest(".items") && !e.target.closest("[data-a]"))
					return this.set({ selected: [], ...close });
				if (close.menu === null || this.s.context) this.set(close);
		}
	}

	dblclick(e) {
		if (e.target.closest("[data-a=item]")) this.set({ preview: true });
	}

	contextMenu(e) {
		const side = e.target.closest("[data-side]");
		if (side) {
			e.preventDefault();
			const nav = this.host.querySelector(".lib-side");
			const y =
				side.getBoundingClientRect().bottom - nav.getBoundingClientRect().top;
			return this.set({
				sideMenu: {
					id: side.dataset.side,
					smart: Boolean(side.dataset.smart),
					y,
				},
			});
		}
		const inItems = e.target.closest(".items");
		if (!inItems) return;
		e.preventDefault();
		const win = this.host.querySelector(".win");
		const box = win.getBoundingClientRect();
		const zoom = box.width / win.offsetWidth;
		const x = Math.min((e.clientX - box.left) / zoom, win.offsetWidth - 260);
		const y = Math.min((e.clientY - box.top) / zoom, win.offsetHeight - 300);
		const item = e.target.closest("[data-a=item]");
		if (item) {
			const id = Number(item.dataset.id);
			const selected = this.s.selected.includes(id) ? this.s.selected : [id];
			this.set({ selected, anchor: id, context: { x, y } });
		} else {
			this.set({ context: { x, y, blank: true } });
		}
	}

	run(index, e) {
		const groups = this.paletteRows();
		const row = groups.flatMap((g) => g.rows)[index];
		if (!row) return;
		if (row.project && !this.s.expanded) return this.openLibrary(row.project);
		if (row.project) {
			this.set({
				palette: null,
				selected: [row.project],
				anchor: row.project,
			});
			return;
		}
		if (row.act === "expand") return this.openLibrary();
		if (row.act === "show-main") return this.showMain();
		if (row.act === "grid" || row.act === "list")
			return this.set({ view: row.act, palette: null });
		this.set({ palette: null });
	}

	input(e) {
		const keep = e.target.dataset.keep;
		if (keep === "search") this.set({ query: e.target.value });
		if (keep === "rename") {
			const value = e.target.value;
			this.s.folders = this.s.folders.map((f) =>
				f.id === this.s.renaming ? { ...f, name: [value, value] } : f,
			);
			return;
		}
		if (e.target.dataset.part === "name" && this.s.smartEditor) {
			this.s.smartEditor = { ...this.s.smartEditor, name: e.target.value };
			const save = this.host.querySelector('[data-a="smart-save"]');
			if (save) save.disabled = !e.target.value.trim();
			return;
		}
		if (e.target.dataset.rule !== undefined) return this.ruleChange(e);
		if (keep === "palette") {
			const typed = e.target.value;
			const scope = { ">": "command", "@": "project", $: "setting" }[typed];
			if (scope && !this.s.palette.scope)
				this.set({ palette: { q: "", scope, index: 0 } });
			else this.set({ palette: { ...this.s.palette, q: typed, index: 0 } });
		}
	}

	ruleChange(e) {
		const i = Number(e.target.dataset.rule);
		const part = e.target.dataset.part;
		const rules = this.s.smartEditor.rules.map((rule, at) => {
			if (at !== i) return rule;
			if (part !== "field") return { ...rule, [part]: e.target.value };
			const field = RULE_FIELDS[e.target.value];
			return {
				field: e.target.value,
				op: field.ops[0][0],
				value: field.values ? field.values[0][0] : "",
			};
		});
		this.set({ smartEditor: { ...this.s.smartEditor, rules } });
	}

	scrub(e) {
		const tile = e.target.closest(".tile");
		const bar = tile?.querySelector(".scrub");
		if (!bar) return;
		const box = tile.querySelector(".thumb").getBoundingClientRect();
		bar.style.right = `${(1 - Math.min(1, Math.max(0, (e.clientX - box.left) / box.width))) * 100}%`;
	}

	key(e) {
		const s = this.s;
		if (
			e.target.dataset?.keep === "rename" &&
			(e.key === "Enter" || e.key === "Escape")
		) {
			e.preventDefault();
			return this.set({ renaming: null });
		}
		const typing = e.target.tagName === "INPUT";
		const ctrl = e.ctrlKey || e.metaKey;
		if (ctrl && e.key.toLowerCase() === "k") {
			e.preventDefault();
			return this.set({
				palette: s.palette
					? null
					: { q: "", scope: null, index: 0, fresh: true },
				context: null,
				menu: null,
			});
		}
		if (s.palette) {
			const count = this.paletteRows().flatMap((g) => g.rows).length;
			if (e.key === "Escape") return this.set({ palette: null });
			if (e.key === "ArrowDown") {
				e.preventDefault();
				return this.set({
					palette: {
						...s.palette,
						index: (s.palette.index + 1) % Math.max(1, count),
					},
				});
			}
			if (e.key === "ArrowUp") {
				e.preventDefault();
				return this.set({
					palette: {
						...s.palette,
						index: (s.palette.index - 1 + count) % Math.max(1, count),
					},
				});
			}
			if (e.key === "Enter") return this.run(s.palette.index, e);
			if (e.key === "Backspace" && !s.palette.q && s.palette.scope)
				return this.set({ palette: { ...s.palette, scope: null } });
			return;
		}
		if (ctrl && e.key.toLowerCase() === "l") {
			e.preventDefault();
			return s.expanded ? this.showMain() : this.openLibrary();
		}
		if (!s.expanded) return;
		if (ctrl && e.key === "1") {
			e.preventDefault();
			return this.set({ view: "grid" });
		}
		if (ctrl && e.key === "2") {
			e.preventDefault();
			return this.set({ view: "list" });
		}
		if (ctrl && e.key.toLowerCase() === "f") {
			e.preventDefault();
			return this.host.querySelector('[data-keep="search"]')?.focus();
		}
		if (e.key === "Escape") {
			if (s.gif) return this.set({ gif: null });
			if (s.dialog) return this.set({ dialog: null });
			if (s.whole) return this.set({ whole: false });
			if (s.preview) return this.set({ preview: false });
			if (s.query) return this.set({ query: "" });
			if (typing) return e.target.blur();
			return this.set({ selected: [], context: null, menu: null });
		}
		if (typing) return;
		if (ctrl && e.key.toLowerCase() === "a") {
			e.preventDefault();
			return this.set({ selected: this.visible().map((item) => item.id) });
		}
		const previewVideo =
			s.preview && this.selectedItems()[0]?.kind !== "screenshot";
		if (e.key === " " && e.target.tagName !== "BUTTON") {
			e.preventDefault();
			if (previewVideo) return this.set({ playing: !s.playing });
			if (s.selected.length) this.set({ preview: !s.preview, whole: false });
		}
		if (s.preview && e.key === "PageUp") return this.step(-1);
		if (s.preview && e.key === "PageDown") return this.step(1);
		if (previewVideo && ["ArrowLeft", "ArrowRight"].includes(e.key))
			return this.set({ playing: false });
		if (s.preview && e.key === "ArrowLeft") return this.step(-1);
		if (s.preview && e.key === "ArrowRight") return this.step(1);
		if (s.preview && e.key.toLowerCase() === "k")
			return this.set({ playing: !s.playing });
		if (s.preview && e.key.toLowerCase() === "f")
			return this.set({ whole: !s.whole });
		if (s.preview) return;
		if (["ArrowRight", "ArrowDown"].includes(e.key)) {
			e.preventDefault();
			this.step(e.key === "ArrowDown" && s.view === "grid" ? 3 : 1);
		}
		if (["ArrowLeft", "ArrowUp"].includes(e.key)) {
			e.preventDefault();
			this.step(e.key === "ArrowUp" && s.view === "grid" ? -3 : -1);
		}
		if (e.key === "Delete" && s.selected.length && !this.anySaving()) {
			if (e.shiftKey) this.remove();
			else this.set({ dialog: { choice: 0 } });
		}
	}
}

const deleteDialog = (item, count, choice, live) => {
	const footer = (label) =>
		`<div class="actions"><button class="btn" ${live ? 'data-a="dialog-cancel"' : ""}>${L("Cancel", "取消")}</button><button class="btn danger" ${live ? 'data-a="dialog-confirm"' : ""}>${label}</button></div>`;
	const keeps = `<p class="note">${L("Exports stay where they are.", "导出文件会保留在原位置。")}</p>`;
	if (item?.compressed) {
		const options = [
			[
				"Only the compressed copy",
				"只删压缩副本",
				"The original stays.",
				"原始视频会保留。",
			],
			[
				"Only the original",
				"只删原始视频",
				"The compressed copy stays.",
				"压缩副本会保留。",
			],
			[
				"The whole project",
				"删除整个项目",
				"Original and compressed copy.",
				"原始视频和压缩副本。",
			],
		];
		return `<div class="dialog"><h3>${L(`Delete “${item.name}”?`, `删除“${item.name}”？`)}</h3><p>${L("Files go to the Recycle Bin.", "文件会移到回收站。")}</p>${options.map(([a, b, c, d], i) => `<div class="radio ${i === choice ? "on" : ""}" ${live ? `data-a="dialog-choice" data-v="${i}"` : ""}><i></i><div>${L(a, b)}<small>${L(c, d)}</small></div></div>`).join("")}${keeps}${footer(L("Delete", "删除"))}</div>`;
	}
	const title = item
		? L(`Delete “${item.name}”?`, `删除“${item.name}”？`)
		: L(`Delete ${count} items?`, `删除 ${count} 项？`);
	return `<div class="dialog"><h3>${title}</h3><p>${L("Files go to the Recycle Bin.", "文件会移到回收站。")}</p>${keeps}${footer(L("Delete", "删除"))}</div>`;
};

const clock = (seconds) =>
	`${Math.floor(seconds / 60)}:${String(Math.round(seconds % 60)).padStart(2, "0")}`;
const gifSizes = [
	["Large", "大", 1],
	["Medium", "中", 2],
	["Small", "小", 4],
];
const gifQualities = [
	["Low", "低"],
	["Medium", "中"],
	["High", "高"],
];
const gifStats = (item, gif) => {
	const [minutes, seconds] = item.dur.split(":").map(Number);
	const total = minutes * 60 + seconds;
	const from = (total * gif.a) / 100;
	const to = (total * gif.b) / 100;
	const [width, height] = item.res.split(" × ").map(Number);
	const fit = Math.max(1, Math.max(width, height) / 1080);
	const sizes = gifSizes.map(([, , by]) => [
		Math.round(width / fit / by / 2) * 2,
		Math.round(height / fit / by / 2) * 2,
	]);
	const [w, h] = sizes[gif.size];
	const bytes = Math.max(1e5, w * h * 15 * (to - from) * 0.06);
	return {
		from,
		to,
		sizes,
		size:
			bytes >= 1048576
				? `${Math.round(bytes / 1048576)} MB`
				: `${Math.ceil(bytes / 1024)} KB`,
		large: bytes > 2e7,
	};
};
const gifDialog = (item, gif, live) => {
	const stats = gifStats(item, gif);
	const on = (name, value) =>
		live
			? `data-a="${name}"${value === undefined ? "" : ` data-v="${value}"`}`
			: "";
	const seconds = (stats.to - stats.from).toFixed(1);
	const saving = gif.saving !== undefined;
	const dim = saving ? ' style="opacity:.5"' : "";
	return `<div class="dialog gif-dialog"><h3>${L("Save as GIF", "存为 GIF")}</h3><p>${L(`The recording “${item.name}” stays as it is.`, `录制“${item.name}”本身不变。`)}</p>
		<span class="thumb gif-thumb">${art(item.art)}</span>
		<div class="gif-range" ${on("gif-range")}${dim}><i></i><b style="left:${gif.a}%;right:${100 - gif.b}%"></b><u style="left:${gif.a}%"></u><u style="left:${gif.b}%"></u></div>
		<div class="gif-times tnum">${clock(stats.from)} – ${clock(stats.to)} · ${L(`${seconds} s`, `${seconds} 秒`)}</div>
		<div class="subhead">${L("Size", "尺寸")}</div>
		<div class="seg block"${dim}>${gifSizes.map(([en, zh], i) => `<button class="${gif.size === i ? "on" : ""}" ${on("gif-size", i)}>${L(en, zh)}</button>`).join("")}</div>
		<div class="subhead">${L("Quality", "画质")}</div>
		<div class="seg block"${dim}>${gifQualities.map(([en, zh], i) => `<button class="${(gif.quality ?? 2) === i ? "on" : ""}" ${on("gif-quality", i)}>${L(en, zh)}</button>`).join("")}</div>
		<div class="gif-estimate tnum ${stats.large ? "warn" : ""}">${stats.large ? icon("triangle-alert", "sm") : ""}<span>${stats.sizes[gif.size].join(" × ")} · ${L(`15 FPS · about ${stats.size}`, `15 帧/秒 · 约 ${stats.size}`)}</span>${stats.large ? `<span>${L("Pick a shorter stretch or a smaller size.", "选短一点，或者换小一点的尺寸。")}</span>` : ""}</div>
		<div class="actions"><button class="btn" ${on("gif-cancel")}>${L("Cancel", "取消")}</button>${saving ? `<button class="btn primary" disabled>${L(`Saving… ${gif.saving}%`, `正在保存… ${gif.saving}%`)}</button>` : `<button class="btn primary" ${on("gif-confirm")}>${L("Save as GIF", "存为 GIF")}</button>`}</div></div>`;
};

const titles = {
	live: [
		"Try it",
		"试一试",
		"Two windows, working. The recording window is small and only records. Library opens the library in its own window beside it, and each closes by itself: closing the library leaves the recording window, closing the recording window hides it to the tray. The two tray buttons under the windows bring either one back. Click, Ctrl- and Shift-click tiles; arrows, Enter, Space, Delete, Ctrl+K, Ctrl+L, Ctrl+1/2, Ctrl+F and Esc all work once the window has focus.",
		"两个能用的窗口。录制窗口很小，只负责录制；点“资源库”，资源库在旁边开成自己的窗口。两个窗口各关各的：关资源库，录制窗口还在；关录制窗口，它藏进托盘。窗口下面的两个托盘按钮可以把任意一个叫回来。单击、Ctrl 或 Shift 点击图块；窗口获得焦点后，方向键、Enter、Space、Delete、Ctrl+K、Ctrl+L、Ctrl+1/2、Ctrl+F 和 Esc 都可以用。",
	],
	states: [
		"Library states",
		"资源库的各种状态",
		"Each tab opens the library window in one state, and each is still interactive. Compressed copies apply to Instant only; each export is its own tile on the Exports tab, whatever project it came from, and also stays in that project's details. A Studio recording whose stop runs late stays in the library while it saves: its card reads Saving… over a moving bar, and Open in editor, Export, Rename and Delete are off in the details, the right-click menu and the batch panel until the save finishes, with Available once saved as their tooltip; Enter, F2 and the Delete key do nothing. There is no dialog or notice; the card turns into a normal one when the save lands. Sort by date, name, size or duration, either way round, from the sort menu. In the list, click a column to sort by it and again to reverse it; type has the tabs instead. A new sort starts newest, A to Z, largest or longest first, and the sort survives a restart. Only date sorting groups by date.",
		"每个标签打开资源库窗口的一种状态，都可以继续操作。压缩副本只用于 Instant 录制；每个导出在“导出”标签页里是独立的卡片，不管来自哪个项目，也仍然显示在该项目的详情里。停止较慢的工作室录制在保存期间也留在资源库里：卡片显示“正在保存…”和一条移动的进度条，详情、右键菜单和批量面板里的“在编辑器中打开”“导出”“重命名”和“删除”都关闭，打开、导出和重命名的提示为“保存完成后可用”，删除的提示为“保存完成后可删除”，Enter、F2 和 Delete 键不起作用，保存完成后才恢复。没有对话框或提示，保存好后卡片变回普通卡片。排序菜单可按日期、名称、大小或时长排序，升序降序都行。列表里点列头按这一列排序，再点一次反过来；类型用上面的分段筛选，不排序。换排序依据时默认最新、A 到 Z、最大或最长在前，排序跨启动记住。只有按日期排序时才分组。",
	],
	hand: [
		"Hand-drawn touches",
		"手绘点缀",
		"Each is drawn once, then holds still, and only one shows in a window. The arrow sits in the recording window's footer beside the Library button, in place of the item count, until the library is first opened. The first recording adds one line, which goes away by itself. Every new recording gets a tick on its card while the card is highlighted. The empty library and no matches are in Library states; settings and the editor have their own on their pages.",
		"每处只画一次，然后静止，一个窗口同时只有一处。箭头放在录制窗口底部、“资源库”按钮旁边，占掉条目数量的位置，第一次打开资源库后消失。第一次录制完成多一句话，它会自己消失。每次录制完成，新卡片高亮时画一个勾。资源库为空和无匹配在“资源库状态”里；设置和编辑器的在各自页面上。",
	],
	windows: [
		"Two windows",
		"两个窗口",
		"The recording window and the library are separate windows that can be open together. Neither one opens, closes or hides the other, so the library can be on screen while you record, and can be what you record.",
		"录制窗口和资源库是两个独立的窗口，可以同时开着。谁也不会替对方开、关或隐藏，所以录制时资源库可以留在屏幕上，也可以把它当作录制对象。",
	],
	palette: [
		"Command palette",
		"命令面板",
		"Ctrl+K in the main window, editor and screenshot editor. It finds commands, settings and projects, filtered by context. Prefixes become a chip in the input; Backspace removes it. No blur behind it, and the recording window keeps its size.",
		"主窗口、编辑器、截图编辑器里按 Ctrl+K 打开。查找命令、设置和项目，按上下文过滤。前缀输入后变成输入框里的标签块，退格删除。背后不模糊，录制窗口大小不变。",
	],
	delete: [
		"Delete and undo",
		"删除和撤销",
		"Deletes go to the Recycle Bin and show Undo for 8 seconds, also on Ctrl+Z. Exports are never touched. Delete opens the dialog; Shift+Delete skips it. Only Instant recordings with a compressed copy get the three-way choice.",
		"删除都进回收站，Toast 带“撤销”，留 8 秒，也可以按 Ctrl+Z。导出文件永远保留。Delete 打开弹框，Shift+Delete 跳过弹框。只有带压缩副本的 Instant 录制才有三选一。",
	],
	gif: [
		"Save as GIF",
		"存为 GIF",
		"GIF is only an export format. An Instant recording gets it from its details or its right-click menu: choose a stretch with the two handles, pick a size and a quality, and read the estimate before saving. Large keeps the recording's size up to 1080 px on the long side; Medium and Small are a half and a quarter of that. Quality is Low, Medium or High, the same three the editor's GIF export offers; High is the default. It is always 15 FPS; anything finer is the editor's export. While it saves, the Save button shows the progress and Cancel stops the save and leaves no file. The GIF joins the recording's exports, and the toast offers Copy and Show in folder. A Studio recording gets a GIF from the editor's export, which can also export only the selected stretch.",
		"GIF 只是一种导出格式。即时录制从详情或右键菜单进入：用两个把手选一段，选尺寸和画质，保存前先看预估大小。“大”保持录制的尺寸，长边最多 1080 px；“中”和“小”是它的一半和四分之一。画质分低、中、高，与编辑器的 GIF 导出相同，默认为高。固定 15 帧/秒，要细调就用编辑器的导出。保存时“存为 GIF”按钮上显示进度，“取消”会停止保存，不留下文件。生成的 GIF 列在这条录制的导出里，提示里可以直接复制或在文件夹中显示。工作室录制在编辑器的导出里得到 GIF，那里也可以只导出选中的一段。",
	],
	folders: [
		"Folders, pins and smart folders",
		"文件夹、置顶和智能文件夹",
		"The sidebar groups items without moving a file. A library folder is a list: an item can be in several, and deleting a folder leaves its items in the library. Pinned items sit together at the top of the sidebar. A smart folder is a saved set of rules (type, date, export state, title) and fills itself; it is worked out again whenever the library changes and when the day changes. Folders, pins and rules live in one file in the storage folder, so they move with it. Cards are drawn from what an item holds: a wave for audio, the first caption words when it has captions, a frame otherwise. A warning mark means the project file could not be read and was rebuilt.",
		"侧栏只归类，不移动任何文件。资源库文件夹是一份清单：一个条目可以在好几个文件夹里，删掉文件夹，条目还在资源库里。置顶的条目集中在侧栏最上面。智能文件夹是一组保存下来的规则（类型、日期、导出状态、标题），会自己装满；资源库一有变化、日期一变，就重新算一遍。文件夹、置顶和规则存在存储文件夹里的一个文件中，跟着存储文件夹走。卡片按条目里有什么来画：音频画波形，有字幕就显示第一句字幕，其他显示画面。带警告标记的条目，说明它的项目文件读不出，已经重建。",
	],
	keys: [
		"Keyboard",
		"键盘",
		"Every action has a keyboard path. Esc unwinds one level at a time inside the window and never closes it. Ctrl+L in the recording window opens the library or brings it forward; in the library it brings the recording window forward. Closing the library closes only the library; closing the recording window hides it to the tray. The large preview works like a review player: a video opens filling the stage without cropping, the arrows step exact frames, a drag on the picture scrubs and stays paused, and the label shows the frame as 0:03 · 87 / 240. In a window the picture sits between the top bar and the controls and nothing is ever drawn over it; on the whole screen the picture takes everything and the controls are hidden; they and the side arrows appear over it only while the pointer is at the bottom edge, and neither other pointer movement nor a key brings them up. The volume is kept until the app closes.",
		"每个操作都能用键盘完成。Esc 在窗口内逐层退，从不关闭窗口。在录制窗口按 Ctrl+L 打开资源库或把它带到前面，在资源库里按则把录制窗口带到前面。关资源库只关资源库；关录制窗口是藏进托盘。大预览按审片播放器的方式工作：视频打开时铺满画面区域而不裁切，方向键精确逐帧，在画面上拖动是逐帧拖动、松手后保持暂停，标签显示帧号，如 0:03 · 87 / 240。在窗口里，画面放在顶栏和控制条之间，任何东西都不会画在它上面；整屏时画面占满屏幕，控制条默认隐藏；只有指针移到屏幕底部时，控制条和两侧箭头才浮出来，指针在别处移动或按键都不会把它们叫出来。音量在应用关闭前一直保留。",
	],
};
for (const [key, [en, zh, leadEn, leadZh]] of Object.entries(titles)) {
	document.getElementById(`t-${key}`).innerHTML = L(en, zh);
	document.getElementById(`l-${key}`).innerHTML = L(leadEn, leadZh);
}

shell({
	here: "main-window-library",
	depth: 1,
	sections: [
		["live", "Try it", "试一试"],
		["states", "Library states", "资源库状态"],
		["hand", "Hand-drawn", "手绘"],
		["windows", "Two windows", "两个窗口"],
		["palette", "Command palette", "命令面板"],
		["delete", "Delete", "删除"],
		["gif", "Save as GIF", "存为 GIF"],
		["folders", "Folders", "文件夹"],
		["keys", "Keyboard", "键盘"],
	],
});

const liveStage = document.getElementById("live-stage");
liveStage.innerHTML = `<div class="desk"><div class="desk-windows"><div id="live-main"></div><div id="live-library" hidden></div></div><div class="desk-tray"><span>${L("Tray", "托盘")}</span><button class="btn" data-tray="main">${L("Open FrameEver", "打开 FrameEver")}</button><button class="btn" data-tray="library">${L("Open library", "打开资源库")}</button></div></div>`;
const liveMainHost = document.getElementById("live-main");
const liveLibraryHost = document.getElementById("live-library");
const bringForward = (host) => {
	host.hidden = false;
	host.querySelector(".win")?.focus();
};
const liveLibrary = new MainWindow(
	liveLibraryHost,
	{ expanded: true },
	{
		showMain: () => bringForward(liveMainHost),
		close: () => {
			liveLibraryHost.hidden = true;
		},
	},
);
const openLiveLibrary = (select) => {
	if (select) liveLibrary.set({ selected: [select], anchor: select });
	bringForward(liveLibraryHost);
};
const liveMain = new MainWindow(
	liveMainHost,
	{ unseen: 2 },
	{
		openLibrary: openLiveLibrary,
		close: () => {
			liveMainHost.hidden = true;
		},
	},
);
liveStage.addEventListener("click", (e) => {
	const tray = e.target.closest("[data-tray]");
	if (!tray) return;
	if (tray.dataset.tray === "main") bringForward(liveMainHost);
	else openLiveLibrary();
});

const tabRow = (id, tabs, on) => {
	const box = document.getElementById(id);
	const draw = (active) => {
		box.innerHTML = `<div class="seg">${tabs.map(([key, en, zh]) => `<button class="${key === active ? "on" : ""}" data-tab="${key}">${L(en, zh)}</button>`).join("")}</div>`;
	};
	draw(tabs[0][0]);
	box.addEventListener("click", (e) => {
		const tab = e.target.closest("[data-tab]");
		if (!tab) return;
		draw(tab.dataset.tab);
		on(tab.dataset.tab);
	});
};

const blank = {
	id: 100,
	get name() {
		return pick("Untitled", "未命名");
	},
	kind: "studio",
	dur: "0:00",
	size: "12 KB",
	mb: 0.01,
	res: "1920 × 1080",
	fps: 60,
	group: "today",
	time: "10:58",
	art: 5,
	tracks: ["No recording", "无录制"],
	exports: [],
	fresh: true,
};
const presets = {
	project: { selected: [1], anchor: 1 },
	instant: { selected: [2], anchor: 2 },
	new: { menu: "new" },
	blank: { items: [blank, ...ITEMS], selected: [100], anchor: 100 },
	none: {},
	batch: { selected: [1, 2, 5, 7], anchor: 7 },
	sort: { sort: "name", dir: 1, menu: "sort" },
	list: { view: "list", selected: [4], anchor: 4 },
	filtered: { status: ["exported"], selected: [1], anchor: 1 },
	queue: { jobs: { 5: 42, 9: 0 } },
	saving: {
		items: [
			{
				...ITEMS[0],
				name: "FrameEver_2026-11-29_10-12",
				size: "—",
				exports: [],
			},
			...ITEMS.slice(1),
		],
		saving: [1],
		selected: [1],
		anchor: 1,
		context: { x: 420, y: 120 },
	},
	none_match: { query: "zzz" },
	empty: { items: [] },
	preview: { selected: [1], anchor: 1, preview: true },
	whole: { selected: [1], anchor: 1, preview: true, whole: true },
	failed: { selected: [1], anchor: 1, playFailed: true },
};
const stateHost = document.getElementById("states-stage");
let stateWindow;
const showState = (key) => {
	stateHost.replaceChildren();
	const host = document.createElement("div");
	stateHost.append(host);
	stateWindow = new MainWindow(host, { expanded: true, ...presets[key] });
};
tabRow(
	"state-tabs",
	[
		["project", "Studio selected", "选中工作室项目"],
		["instant", "Instant with a copy", "带压缩副本的即时录制"],
		["new", "New menu", "新建菜单"],
		["blank", "Blank project", "空白项目"],
		["none", "Nothing selected", "无选中"],
		["batch", "Several selected", "批量"],
		["queue", "Compressing", "压缩队列"],
		["saving", "Still saving", "仍在保存"],
		["sort", "Sort menu", "排序菜单"],
		["list", "List", "列表"],
		["filtered", "Filtered", "筛选"],
		["none_match", "No matches", "无匹配"],
		["empty", "Empty", "空状态"],
		["preview", "Space preview", "空格预览"],
		["whole", "Whole screen", "整屏"],
		["failed", "Won't play", "无法播放"],
	],
	showState,
);
showState("project");

const fresh = { ...ITEMS[0], fresh: true, exports: [] };
const handPresets = {
	hint: { firstRun: true, items: [] },
	first: {
		expanded: true,
		firstLine: true,
		items: [fresh],
		selected: [1],
		anchor: 1,
	},
	every: {
		expanded: true,
		items: [fresh, ...ITEMS.slice(1)],
		selected: [1],
		anchor: 1,
	},
};
const handHost = document.getElementById("hand-stage");
const showHand = (key) => {
	handHost.replaceChildren();
	const host = document.createElement("div");
	handHost.append(host);
	new MainWindow(host, handPresets[key]);
};
tabRow(
	"hand-tabs",
	[
		["hint", "First run", "第一次使用"],
		["first", "First recording", "第一次录制完成"],
		["every", "Every recording", "每次录制完成"],
	],
	showHand,
);
showHand("hint");

document.getElementById("windows-steps").innerHTML = [
	[
		"What to record",
		"录什么",
		"Four columns of one width: display, window and area record the screen and each fill a column; camera and audio record without it and share the fourth column as two half-height tiles in the same card style. Each is one click. The screenshot button is in the title bar: it captures the chosen display at once, opens the picker for a window or an area, and with Camera only or Audio only chosen opens the picker to choose what to capture, so it is never off. Start recording spans the full width. Audio only records the microphone and system audio with no screen and no camera, in Studio or Instant. The camera row reads Not recorded. It needs a microphone or system audio; with neither, Start recording is off and its tooltip says so. The recording opens in the editor’s Audio only view.",
		"四列一样宽：显示器、窗口、区域录屏幕，各占一列；摄像头、音频不录屏幕，在第四列叠成两个半高的磁贴，卡片样式相同。每个都是点一下。截图按钮在标题栏：选了显示器就直接截取，选了窗口或区域就打开选择器，选了“仅摄像头”或“仅音频”则打开选择器让你选截哪里，所以它不会不可用。“开始录制”占满整行。“仅音频”只录麦克风和系统声音，不录屏幕和摄像头，工作室和即时模式都可用。摄像头一行显示“不录制”。需要有麦克风或系统声音；两者都没有时“开始录制”不可用，悬停提示说明原因。录完在编辑器的“仅音频”视图里打开。",
	],
	[
		"Opening the library",
		"打开资源库",
		"The Library button, Ctrl+L, the tray's Open library, Show in library after a recording and the editor's Library button all do one thing: open the library window, or bring it forward if it is open. The recording window does not move, resize or hide. The library just appears; nothing animates.",
		"“资源库”按钮、Ctrl+L、托盘的“打开资源库”、录完后的“在资源库中显示”、编辑器的“资源库”按钮，做的是同一件事：打开资源库窗口，已经开着就把它带到前面。录制窗口不移动、不变大小、不隐藏。资源库直接出现，没有动画。",
	],
	[
		"Closing",
		"关闭",
		"The library's close button closes the library and nothing else. The recording window's close button hides it to the tray, as before. With both closed, FrameEver stays in the tray.",
		"资源库的关闭按钮只关资源库。录制窗口的关闭按钮和以前一样，把它藏进托盘。两个都关了，FrameEver 还在托盘里。",
	],
	[
		"While recording",
		"录制时",
		"Starting a recording puts the recording window away as the setting says (hide or minimise). The library window is left exactly where it is, and it can be picked as the window to record.",
		"开始录制时，录制窗口按设置收起（隐藏或最小化）。资源库窗口原样留着，也可以把它选作要录的窗口。",
	],
	[
		"Size and place",
		"大小和位置",
		"The library opens at 1200 × 760 the first time, no smaller than 900 × 600, and remembers its own size, place and maximised state. The recording window remembers its own place. FrameEver starts with only the recording window.",
		"资源库第一次打开是 1200×760，最小 900×600，自己记住大小、位置和是否最大化。录制窗口记住自己的位置。FrameEver 启动时只开录制窗口。",
	],
]
	.map(
		([a, b, c, d]) =>
			`<div class="card"><b>${L(a, b)}</b><span class="body">${L(c, d)}</span></div>`,
	)
	.join("");

const paletteLeft = document.createElement("div");
paletteLeft.className = "stage";
document.getElementById("palette-pair").append(paletteLeft);
const compactPalette = document.createElement("div");
paletteLeft.append(compactPalette);
new MainWindow(compactPalette, { palette: { q: "", scope: null, index: 0 } });
document.getElementById("palette-pair").insertAdjacentHTML(
	"beforeend",
	`<div class="card"><h3>${L("How it sits", "位置和行为")}</h3><dl class="info" style="grid-template-columns:96px minmax(0,1fr)">${[
		[
			["Position", "位置"],
			[
				"Centred, a fifth of the way down, at most 640 px wide or window width − 24 px, so compact nearly fills the window's width.",
				"水平居中，离顶部约 1/5 窗口高；宽度取“窗口宽减 24 px”和 640 px 的较小值，所以紧凑态基本撑满窗口宽。",
			],
		],
		[
			["Open and close", "打开和关闭"],
			[
				"150 ms decelerate fade and a small drop; 100 ms to close. Ctrl+K again closes it.",
				"150 ms 减速淡入并轻微下移，关闭 100 ms。再按一次 Ctrl+K 关闭。",
			],
		],
		[
			["Empty input", "空输入"],
			[
				"Up to 5 recent commands and 5 recent projects, with the prefixes in the footer.",
				"最近用过的命令最多 5 条、最近打开的项目最多 5 个，底部提示前缀。",
			],
		],
		[
			["Results", "结果"],
			[
				"Commands run. Settings open the settings window at that row with a brief highlight. Projects: Enter opens, Shift+Enter shows in the library.",
				"命令直接执行；设置项打开设置窗口，跳到那一行并闪一下高亮；项目按 Enter 打开，Shift+Enter 在资源库中显示。",
			],
		],
		[
			["While recording", "录制中"],
			["Only stop, pause and restart.", "只列停止、暂停、重新开始。"],
		],
		[
			["Matching", "匹配"],
			[
				"Fuzzy. The Chinese UI matches Chinese and English names; no pinyin in 1.0.",
				"模糊匹配。中文界面同时匹配中文名和英文名；1.0 不做拼音。",
			],
		],
	]
		.map(([a, b]) => `<dt>${L(...a)}</dt><dd>${L(...b)}</dd>`)
		.join("")}</dl></div>`,
);

const paletteHost = document.getElementById("palette-stage");
const paletteStates = {
	mixed: { palette: { q: "exp", scope: null, index: 0 } },
	commands: { palette: { q: "", scope: "command", index: 0 } },
	projects: { palette: { q: "", scope: "project", index: 1 } },
	settings: { palette: { q: "", scope: "setting", index: 0 } },
	nothing: { palette: { q: "zzz", scope: null, index: 0 } },
	recording: { palette: { q: "", scope: null, index: 0 }, recording: true },
};
const showPalette = (key) => {
	paletteHost.replaceChildren();
	const host = document.createElement("div");
	paletteHost.append(host);
	new MainWindow(host, {
		expanded: true,
		selected: [1],
		anchor: 1,
		...paletteStates[key],
	});
};
tabRow(
	"palette-tabs",
	[
		["mixed", "Mixed search", "混搜"],
		["commands", "> Commands", "> 命令"],
		["projects", "@ Projects", "@ 项目"],
		["settings", "$ Settings", "$ 设置"],
		["nothing", "No results", "没有结果"],
		["recording", "While recording", "录制中"],
	],
	showPalette,
);
showPalette("mixed");

document.getElementById("delete-grid").innerHTML = [
	[
		L("One item", "一个条目"),
		`<div class="static-dialog">${deleteDialog(ITEMS[0], 1, 0, false)}</div>`,
	],
	[
		L("Instant with a compressed copy", "带压缩副本的即时录制"),
		`<div class="static-dialog">${deleteDialog(ITEMS[1], 1, 0, false)}</div>`,
	],
	[
		L("Several items, and the toast", "多个条目和提示"),
		`<div class="static-dialog">${deleteDialog(null, 4, 0, false)}</div><div class="toast" style="margin-top:12px"><span class="grow">${L("Deleted 4 items", "已删除 4 项")}</span><button class="btn ghost">${L("Undo", "撤销")}</button></div>`,
	],
]
	.map(([title, body]) => `<div><div class="label">${title}</div>${body}</div>`)
	.join("");

const gifSource = ITEMS.find((item) => item.kind === "instant");
document.getElementById("gif-grid").innerHTML = [
	[
		L("A short stretch", "一小段"),
		`<div class="static-dialog">${gifDialog(gifSource, { a: 20, b: 60, size: 1 }, false)}</div>`,
	],
	[
		L("Too large to share easily", "太大，不方便分享"),
		`<div class="static-dialog">${gifDialog(gifSource, { a: 0, b: 100, size: 0 }, false)}</div>`,
	],
	[
		L("Saving", "保存中"),
		`<div class="static-dialog">${gifDialog(gifSource, { a: 20, b: 60, size: 1, saving: 42 }, false)}</div>`,
	],
	[
		L("Saved", "保存后"),
		`<div class="toast"><span class="grow">${L(`Saved ${gifSource.name}.gif`, `已保存 ${gifSource.name}.gif`)}</span><button class="btn ghost">${L("Copy", "复制")}</button><button class="btn ghost">${L("Show in folder", "在文件夹中显示")}</button></div>`,
	],
]
	.map(([title, body]) => `<div><div class="label">${title}</div>${body}</div>`)
	.join("");

const keyRows = (rows) =>
	rows
		.map(
			([en, zh, ...keys]) =>
				`<div class="key-row"><span>${L(en, zh)}</span><span class="keys">${keys.map((k) => `<span class="kbd">${k}</span>`).join("")}</span></div>`,
		)
		.join("");
document.getElementById("keys-grid").innerHTML =
	`<div class="card"><h3>${L("Library", "资源库")}</h3>${keyRows([
		["Move, extend selection", "移动、扩选", "←↑→↓", "Shift ←↑→↓"],
		["Open", "打开", "Enter"],
		["Preview", "预览", "Space"],
		["Rename", "重命名", "F2"],
		["Delete…", "删除…", "Del"],
		["Delete without asking", "直接删除", "Shift Del"],
		["Copy file", "复制文件", "Ctrl C"],
		["Drag the same file out", "拖出同样的文件", "Drag"],
		["Select all", "全选", "Ctrl A"],
		["Search", "搜索", "Ctrl F"],
		["Thumbnail size", "缩略图大小", "Ctrl =", "Ctrl -"],
		["Grid, list", "网格、列表", "Ctrl 1", "Ctrl 2"],
		["Back out one level", "逐层退出", "Esc"],
	])}<div class="label" style="margin-top:12px">${L("Dragging a Studio project with no export", "拖动没有导出的工作室项目")}</div><div class="drag-notice">${L("Export this project first to drag it out", "先导出这个项目才能拖出")}</div><div class="label" style="margin-top:12px">${L("Dragging a selection with some left out", "拖动部分无法拖出的选择")}</div><div class="drag-notice">${L("Left out 2 with no file to drag", "已略过 2 项没有可拖出文件的项目")}</div><div class="label" style="margin-top:12px">${L("Dragging an Instant recording whose video is missing", "拖动缺少视频的即时录制")}</div><div class="drag-notice">${L("Its file is missing, so it can't be dragged", "找不到它的文件，无法拖出")}</div></div><div class="card"><h3>${L("Window", "窗口")}</h3>${keyRows(
		[
			["Command palette", "命令面板", "Ctrl K"],
			["Library, recording window", "资源库、录制窗口", "Ctrl L"],
		],
	)}<h3 style="margin-top:16px">${L("Preview: video", "预览：视频")}</h3>${keyRows(
		[
			["One frame back, forward", "后退、前进一帧", "←", "→"],
			["Scrub frame by frame", "逐帧拖动", L("Drag", "拖动")],
			["Play, pause", "播放、暂停", "Space", "K", L("Click", "单击")],
			["Whole screen", "整屏", "F", L("Double-click", "双击")],
			[
				"Move a zoomed picture",
				"移动放大的画面",
				L("Middle drag", "中键拖动"),
				L("Space + drag", "空格 + 拖动"),
			],
			["Previous, next item", "上一个、下一个", "PgUp", "PgDn"],
			["Back, forward 5 s", "后退、前进 5 秒", "J", "L"],
			["Mute", "静音", "M"],
			["Loop", "循环", "R"],
			["Actual size, fit to window", "原始大小、适应窗口", "Z"],
			["Zoom at the pointer", "以指针处缩放", L("Wheel", "滚轮")],
			["Close", "关闭", "Esc"],
		],
	)}<h3 style="margin-top:16px">${L("Preview: screenshot", "预览：截图")}</h3>${keyRows(
		[
			["Previous, next", "上一个、下一个", "←", "→", "PgUp", "PgDn"],
			["Actual size, fit to window", "原始大小、适应窗口", "Z"],
			[
				"Same, at the clicked point",
				"同上，以点击处为准",
				L("Double-click", "双击"),
			],
			["Zoom at the pointer", "以指针处缩放", L("Wheel", "滚轮")],
			["Move a zoomed picture", "移动放大的画面", L("Drag", "拖动")],
			["Whole screen", "整屏", "F"],
			["Close", "关闭", "Space", "Esc"],
		],
	)}</div>`;

onChange(() => {
	for (const input of document.querySelectorAll("[data-ph-en]"))
		input.placeholder = pick(input.dataset.phEn, input.dataset.phZh);
	liveMain.render();
	liveLibrary.render();
});

const folderPresets = {
	folder: { place: "f:launch", selected: [1], anchor: 1 },
	smart: { place: "s:to-export" },
	editor: {
		place: "s:to-export",
		smartEditor: {
			id: "to-export",
			name: "To export this week",
			match: "all",
			rules: [
				{ field: "export", op: "is", value: "unexported" },
				{ field: "date", op: "last", value: "7" },
				{ field: "title", op: "lacks", value: "draft" },
			],
		},
	},
	add: {
		selected: [4],
		anchor: 4,
		context: { x: 520, y: 220, folders: true },
	},
	menu: {
		place: "f:support",
		selected: [2],
		anchor: 2,
		context: { x: 520, y: 200 },
	},
	cards: { selected: [8], anchor: 8, type: "studio" },
	side: { place: "f:tutorials", sideMenu: { id: "tutorials", y: 210 } },
	empty: { folders: [], smart: [], pins: [] },
	narrow: { narrow: true },
};
const folderHost = document.getElementById("folders-stage");
const showFolders = (key) => {
	folderHost.replaceChildren();
	const host = document.createElement("div");
	folderHost.append(host);
	new MainWindow(host, { expanded: true, ...folderPresets[key] });
};
tabRow(
	"folders-tabs",
	[
		["folder", "A folder", "文件夹"],
		["smart", "A smart folder", "智能文件夹"],
		["editor", "Editing rules", "编辑规则"],
		["add", "Add to folder", "加入文件夹"],
		["menu", "Right-click in a folder", "文件夹里右键"],
		["cards", "Cards and a rebuilt item", "卡片和重建的条目"],
		["side", "Folder menu", "文件夹菜单"],
		["empty", "No folders yet", "还没有文件夹"],
		["narrow", "Narrow window", "窄窗口"],
	],
	showFolders,
);
showFolders("folder");

const folderRows = [
	[
		"New folder",
		"新建文件夹",
		"+ beside Folders, or Add to folder › New folder… on a selection (the selection goes in). It opens named, ready to rename.",
		"“文件夹”旁边的 +，或者对选中的条目用“加入文件夹 › 新建文件夹…”（选中的条目放进去）。建好后直接进入重命名。",
	],
	[
		"Add to a folder",
		"加入文件夹",
		"Drag items onto a folder in the sidebar; right-click › Add to folder; or + under Folders in the details. Items can be in several folders.",
		"把条目拖到侧栏的文件夹上；右键 ›“加入文件夹”；或在详情的“文件夹”下点 +。一个条目可以在几个文件夹里。",
	],
	[
		"Take out of a folder",
		"移出文件夹",
		"Right-click › Remove from (the folder) while that folder is open, or the × on its chip in the details. The item stays in the library.",
		"打开那个文件夹时右键 ›“移出”，或点详情里文件夹标签上的 ×。条目仍在资源库里。",
	],
	[
		"Pin, unpin",
		"置顶、取消置顶",
		"Right-click › Pin. Pinned items lead All items as their own group, Pinned shows in the sidebar once anything is pinned, and pinned cards carry a small mark.",
		"右键 ›“置顶”。置顶条目在“全部”里排在最前面，自成一组；有置顶条目时侧栏出现“已置顶”；置顶的卡片带一个小标记。",
	],
	[
		"Rename, delete a folder",
		"重命名、删除文件夹",
		"Right-click the folder, or F2 and Delete while it has focus. Deleting a folder never deletes items.",
		"右键文件夹，或者它获得焦点时按 F2、Delete。删除文件夹不会删除条目。",
	],
	[
		"Smart folder rules",
		"智能文件夹规则",
		"Type (Studio, Instant, Screenshot, Audio only, Export), Date (in the last / older than), Export state (the Status filters), Size (larger / smaller than 100 MB, 500 MB, 1 GB, 5 GB), Title (contains, does not contain, is, starts with). Match all or any. The dialog counts matches as you edit.",
		"类型（工作室、即时、截图、仅音频、导出）、日期（最近／早于）、导出状态（即“状态”筛选的几项）、大小（大于／小于 100 MB、500 MB、1 GB、5 GB）、标题（包含、不包含、是、开头是）。符合全部或任一。编辑时对话框实时显示有几项符合。",
	],
	[
		"Example smart folders",
		"示例智能文件夹",
		"The first time the library opens, it adds four smart folders as examples: Last 7 days, To export this week, Large files (over 500 MB) and Untouched for a month (older than 30 days, not exported). They are ordinary smart folders: rename, edit or delete them. A deleted example never comes back. Type and Status stay in the toolbar, so no example repeats them.",
		"资源库第一次打开时加上四个示例智能文件夹：最近 7 天、本周待导出、大文件（大于 500 MB）、一个月没动（早于 30 天且未导出）。它们就是普通的智能文件夹，可以改名、改规则、删除；删掉的不会再回来。类型和状态在工具条里已经有了，示例不重复它们。",
	],
	[
		"New blank project",
		"新建空白项目",
		"The plus button beside Import opens the New menu, which has one item for now: Blank project (空白项目). It makes an Untitled Studio project with no recording and opens it in the editor on its slate. File › New blank project (File menu, no picture here) does the same. Until something is added the card is an ordinary project card, 0:00 long; the editor's From a recording refuses it.",
		"导入旁边的加号按钮打开“新建”菜单，目前只有一项：空白项目。它新建一个没有录制的“未命名”工作室项目，并在编辑器里打开起始页。文件 ›“新建空白项目”（文件菜单，这里没有画面）做同样的事。在添加内容之前，卡片就是一张普通的项目卡片，时长 0:00；编辑器的“来自录制”不接受它。",
	],
	[
		"Search, type tabs, Status, sort",
		"搜索、类型标签、状态、排序",
		"Work inside whatever the sidebar shows.",
		"在侧栏当前选中的范围里生效。",
	],
	[
		"Where it is stored",
		"存在哪里",
		"One library file in the storage folder. A renamed or moved project keeps its folders; a project that is gone drops out quietly. A scan that fails or stops early never removes memberships.",
		"存储文件夹里的一个资源库文件。项目改名或移动后仍在原来的文件夹里；不在了的项目悄悄移出。扫描失败或中途停下时，不会删掉任何归属。",
	],
	[
		"Rebuilt items",
		"重建的条目",
		"A warning mark on the card; the details say the recording is intact and show the kept copy of the old file.",
		"卡片上有警告标记；详情里说明录制内容完好，并可显示旧文件留下的副本。",
	],
	[
		"Window size",
		"窗口大小",
		"The library first opens at 1440 × 860, shrunk to fit a smaller screen, and then remembers its size. It can go down to 900 × 600. Below about 1100 wide the sidebar folds away by itself; the sidebar button at the left of the toolbar (Ctrl+\\) shows or hides it, and that choice is remembered.",
		"资源库第一次打开是 1440 × 860，屏幕小就缩到放得下，之后记住你调的大小。最小可以到 900 × 600。窗口窄于约 1100 时侧栏自动收起；工具条最左边的侧栏按钮（Ctrl+\\）显示或隐藏它，并记住你的选择。",
	],
	[
		"Not taken from upstream",
		"没有从 upstream 拿来的",
		"The magazine layout (we keep grid and list), and notes, people and meeting app icons (ADR-0012).",
		"杂志式布局（我们保留网格和列表），以及笔记、人物和会议应用图标（ADR-0012）。",
	],
];
document.getElementById("folders-table").innerHTML =
	`<table class="table folder-table"><thead><tr><th>${L("What", "操作")}</th><th>${L("Where", "在哪里")}</th></tr></thead><tbody>${folderRows.map(([en, zh, wen, wzh]) => `<tr><td>${L(en, zh)}</td><td>${L(wen, wzh)}</td></tr>`).join("")}</tbody></table><p class="note">${L("New glyphs for the app: pin (shown here as flag) and folder-search for smart folders (shown here as list-filter).", "应用需要的新图标：pin（这里暂用 flag）和智能文件夹用的 folder-search（这里暂用 list-filter）。")}</p>`;
