const { L, icon, pick, shell, onChange } = FE;

const MICS = ["Default · Realtek Audio", "USB Microphone", "AirPods Pro"];
const CAMS = ["Logitech C920", "OBS Virtual Camera"];

const live = {
	mode: "studio",
	sec: 83,
	paused: false,
	muted: false,
	mic: 1,
	startedMic: true,
	cam: 0,
	startedCam: true,
	preview: true,
	pop: null,
	open: null,
	ask: null,
	hidden: false,
	draw: false,
	colour: 0,
	tool: "pencil",
	issue: null,
	issueHidden: false,
	marks: 2,
};
const opt = {
	mode: "studio",
	open: false,
	quality: "balanced",
	res: "1080",
	fps: "60",
	instantFps: "60",
	countdown: "3",
	autostop: "0",
	cursor: true,
	keys: true,
	clicks: false,
	input: false,
	device: "auto",
	size: "60",
	opacity: "80",
	corner: "bl",
};

const fmt = (sec) => {
	const h = Math.floor(sec / 3600);
	const m = Math.floor((sec % 3600) / 60);
	const s = String(sec % 60).padStart(2, "0");
	return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
};
const seg = (name, value, options) =>
	`<div class="seg" data-seg="${name}">${options.map(([v, en, zh]) => `<button class="${value === v ? "on" : ""}" data-v="${v}">${zh === undefined ? en : L(en, zh)}</button>`).join("")}</div>`;
const btn = (a, name, title, cls = "", extra = "") =>
	`<button class="rb-btn ${cls}" data-a="${a}" title="${title}" aria-label="${title}" ${extra}>${name}</button>`;
const keys = (...list) =>
	list.map((key) => `<span class="kbd">${key}</span>`).join(" ");
const grip = () =>
	`<button class="rb-grip" tabindex="-1" aria-hidden="true" title="${pick("Drag to move", "拖动以移动")}">${icon("grip-vertical", "sm")}</button>`;
const sep = () => `<span class="rb-sep"></span>`;

const mic = (s) => {
	if (s.micState === "lost")
		return btn(
			"pop",
			icon("mic-off"),
			pick("Microphone disconnected", "麦克风已断开"),
			"alert",
		);
	if (!s.startedMic)
		return btn(
			"noop",
			icon("mic-off"),
			pick("No microphone", "无麦克风"),
			"",
			"disabled",
		);
	if (s.muted)
		return btn("mute", icon("mic-off"), pick("Unmute", "取消静音"), "muted");
	const meter = `<span class="rb-meter"><b></b></span>`;
	if (s.mode === "instant")
		return btn("mute", icon("mic") + meter, pick("Mute", "静音"));
	return `<span class="rb-btn" style="cursor:default" title="${pick("Microphone", "麦克风")}">${icon("mic")}${meter}</span>`;
};

const timeLabel = (s) => {
	const t = fmt(s.sec);
	if (s.phase === "countdown")
		return `<span class="rb-time quiet tnum">${L(`Starts in ${s.count}`, `${s.count} 秒后开始`)}</span>`;
	if (s.phase === "starting")
		return `<span class="rb-time quiet">${icon("rotate-ccw", "sm rb-spin")}${L("Starting…", "正在开始…")}</span>`;
	if (s.phase === "saving")
		return `<span class="rb-time quiet">${icon("rotate-ccw", "sm rb-spin")}${L("Saving…", "正在保存…")}</span>`;
	if (s.phase === "pausing")
		return `<span class="rb-time quiet tnum">${L("Pausing…", "正在暂停…")}</span>`;
	if (s.phase === "resuming")
		return `<span class="rb-time quiet tnum">${L("Resuming…", "正在继续…")}</span>`;
	if (s.paused)
		return `<span class="rb-time warn tnum">${icon("pause", "sm solid")}${L("Paused", "已暂停")} <span data-time>${t}</span></span>`;
	return `<span class="rb-time tnum"><span data-time>${t}</span></span>`;
};

const askCard = (s) => {
	const [title, body, verb] =
		s.ask === "restart"
			? [
					L("Restart this recording?", "重新开始录制？"),
					L(
						"What you've recorded so far is discarded. This can't be undone.",
						"已录内容会被丢弃，无法撤销。",
					),
					L("Restart", "重新开始"),
				]
			: [
					L("Delete this recording?", "删除这段录制？"),
					L(
						"It won't be saved. This can't be undone.",
						"这段录制不会保存，无法撤销。",
					),
					L("Delete", "删除"),
				];
	return `<div class="pop ask-card" role="alertdialog"><div class="ask-text"><b>${title}</b><p>${body}</p></div><div class="ask-actions"><button class="btn" data-a="ask-no">${L("Cancel", "取消")}</button><button class="btn danger" data-a="ask-yes">${verb}</button></div></div>`;
};

const busy = (s) =>
	["countdown", "starting", "saving", "pausing", "resuming"].includes(s.phase);
const pauseBtn = (s) =>
	s.paused
		? btn(
				"pause",
				icon("play", "solid"),
				pick("Resume  Ctrl Shift P", "继续  Ctrl Shift P"),
				"resume",
				busy(s) ? "disabled" : "",
			)
		: btn(
				"pause",
				icon("pause", "solid"),
				pick("Pause  Ctrl Shift P", "暂停  Ctrl Shift P"),
				"",
				busy(s) ? "disabled" : "",
			);
const stopBtn = (s) =>
	`<button class="rb-stop" data-a="stop" title="${pick("Stop  Ctrl Shift S", "停止  Ctrl Shift S")}" aria-label="${pick("Stop", "停止")}" ${s.phase === "saving" ? "disabled" : ""}><span class="stop-glyph"></span></button>`;
const warnBtn = (s) =>
	s.issue
		? btn(
				"issue",
				icon("triangle-alert"),
				pick("Recording issue", "录制问题"),
				"alert",
			)
		: "";

const inputOn = (mode) => (mode === "instant" ? opt.input : opt.keys);
const inputTitle = (mode) => {
	const state = inputOn(mode) ? pick("On", "开") : pick("Off", "关闭");
	const name =
		mode === "instant"
			? pick("Show input", "显示操作")
			: pick("Record input", "记录操作输入");
	return `${name}: ${state}`;
};
const inputBtn = (s) =>
	btn(
		"input",
		icon("keyboard"),
		inputTitle(s.mode),
		inputOn(s.mode) ? "on" : "",
		busy(s) ? "disabled" : "",
	);

const markBtn = (s) =>
	s.mode === "studio" && !busy(s)
		? `<button class="rb-btn mark" data-a="mark" title="${pick("Add chapter mark", "添加章节标记")}" aria-label="${pick("Add chapter mark", "添加章节标记")}">${icon("flag")}${s.marks ? `<span class="mark-count tnum">${s.marks > 99 ? "99+" : s.marks}</span>` : ""}</button>`
		: "";

const endBtn = (s) =>
	s.phase === "countdown"
		? btn("stop", icon("x"), pick("Cancel", "取消"))
		: stopBtn(s);
const bar = (
	s,
) => `<div class="rb ${s.paused ? "paused" : ""}" role="toolbar" aria-label="${pick("Recording controls", "录制控制条")}">
	${grip()}${endBtn(s)}${timeLabel(s)}${sep()}${mic(s)}${pauseBtn(s)}${btn("ask-restart", icon("rotate-ccw"), pick("Restart", "重新开始"), "", busy(s) ? "disabled" : "")}${warnBtn(s)}${sep()}
	${btn("ask-delete", icon("trash"), pick("Delete", "删除"), "", busy(s) ? "disabled" : "")}${markBtn(s)}${btn("draw", icon("pencil"), pick("Draw on screen", "屏幕画笔"), s.draw ? "on" : "", busy(s) ? "disabled" : "")}${inputBtn(s)}${btn("pop", icon("sliders-horizontal"), pick("Recording options", "录制选项"), s.pop ? "on" : "")}</div>`;

const device = (id, ic, en, zh, value, off, list, s, chosen) => {
	const locked = off;
	const open = s.open === id && !locked;
	const rows = open
		? list
				.map(
					(name, i) =>
						`<button class="pop-row sub" data-a="pick-${id}" data-v="${i}"><span class="grow">${name}</span>${i === chosen ? icon("check", "sm") : ""}</button>`,
				)
				.join("")
		: "";
	return `<button class="pop-row" data-a="open-${id}" ${locked ? "disabled" : ""}>${icon(ic, "sm")}<span class="grow">${L(en, zh)}</span><em>${locked ? L("Not in this recording", "本次未使用") : value}</em>${locked ? "" : icon(open ? "chevron-up" : "chevron-down", "sm")}</button>${rows}`;
};

const popover = (s) => {
	const mode =
		s.mode === "studio" ? L("Studio", "工作室") : L("Instant", "即时");
	return `<div class="pop" role="dialog" aria-label="${pick("Recording options", "录制选项")}">
		<div class="pop-head tnum">${icon(s.mode === "studio" ? "clapperboard" : "zap", "sm")}<span>${mode} · ${L("Display", "显示器")} · 2560 × 1440 · ${L("60 FPS", "60 帧/秒")}</span></div><hr>
		${device("mic", "mic", "Microphone", "麦克风", MICS[s.mic], !s.startedMic, MICS, s, s.mic)}
		${device("cam", "webcam", "Camera", "摄像头", CAMS[s.cam], !s.startedCam, CAMS, s, s.cam)}
		<button class="pop-row" data-a="preview" ${s.startedCam ? "" : "disabled"}>${icon("maximize", "sm")}<span class="grow">${L("Show camera preview", "显示摄像头预览")}</span><span class="switch ${s.preview && s.startedCam ? "on" : ""}"></span></button><hr>
		<button class="pop-row" data-a="hide">${icon("eye-off", "sm")}<span class="grow">${L("Hide controls", "隐藏控制条")}</span>${keys("Ctrl", "Shift", "H")}</button>
	</div>`;
};

const drawStrip = (
	s,
) => `<div class="draw-strip" role="toolbar" aria-label="${pick("Drawing tools", "画笔工具")}">
	${[
		["pencil", "Pen", "画笔"],
		["highlighter", "Highlighter", "荧光笔"],
		["arrow-up-right", "Arrow", "箭头"],
		["square", "Rectangle", "矩形"],
	]
		.map(([n, en, zh]) =>
			btn(
				"tool",
				icon(n, "sm"),
				pick(en, zh),
				s.tool === n ? "on" : "",
				`data-v="${n}"`,
			),
		)
		.join("")}
	${sep()}${["var(--primary)", "var(--danger)", "var(--warning)"].map((c, i) => `<button class="swatch ${s.colour === i ? "on" : ""}" style="background:${c}" data-a="colour" data-v="${i}" aria-label="${pick("Colour", "颜色")} ${i + 1}"></button>`).join("")}
	${sep()}${btn("undo-ink", icon("undo-2", "sm"), pick("Undo", "撤销"))}${btn("clear-ink", icon("eraser", "sm"), pick("Clear", "清除"))}</div>`;

const issues = {
	mic: [
		"warn",
		"Microphone disconnected. Recording silence until it's back.",
		"麦克风已断开。在它恢复之前录入的是静音。",
	],
	cam: [
		"warn",
		"Camera disconnected. Recording continues without it.",
		"摄像头已断开。录制继续，只是没有摄像头画面。",
	],
	switch: [
		"warn",
		"Couldn't switch to USB Microphone. The recording continues.",
		"无法切换到 USB Microphone。录制继续。",
	],
	storage: [
		"warn",
		"Low storage. FrameEver will stop soon to save your recording.",
		"存储空间不足。帧刻即将停止，以保存你的录制。",
	],
	minimized: [
		"warn",
		"The window is minimized, so its picture is frozen. Open it again.",
		"窗口已最小化，画面停住了。重新打开它。",
	],
	pause: [
		"bad",
		"Couldn't confirm the capture state. Stop to save what you have.",
		"无法确认录制状态。点停止保存已录内容。",
	],
	disk: [
		"bad",
		"Couldn't resume. There isn't enough disk space. Free up space and try again, or stop to save.",
		"无法继续录制。磁盘空间不足，清理后再试，或点停止保存。",
	],
};
const issueCard = (key, dismiss = true) => {
	const [kind, en, zh] = issues[key];
	return `<div class="issue ${kind === "bad" ? "bad" : ""}" role="status">${icon("triangle-alert", "sm")}<span>${L(en, zh)}</span>${dismiss ? `<button data-a="dismiss" aria-label="${pick("Dismiss", "关闭")}">${icon("x", "sm")}</button>` : ""}</div>`;
};

const wall = `<svg class="wall" viewBox="0 0 960 540" preserveAspectRatio="xMidYMid slice" aria-hidden="true"><rect width="960" height="540" fill="#3A3A3A"/><rect x="60" y="40" width="840" height="460" rx="10" fill="#EDEDED"/><rect x="60" y="40" width="840" height="36" rx="10" fill="#555555"/><rect x="60" y="76" width="190" height="424" fill="#DEDEDE"/><rect x="84" y="104" width="130" height="10" rx="3" fill="#A8A8A8"/><rect x="84" y="128" width="100" height="10" rx="3" fill="#C4C4C4"/><rect x="84" y="152" width="120" height="10" rx="3" fill="#C4C4C4"/><rect x="284" y="104" width="280" height="18" rx="4" fill="#555555"/><rect x="284" y="140" width="560" height="9" rx="3" fill="#A8A8A8"/><rect x="284" y="160" width="510" height="9" rx="3" fill="#A8A8A8"/><rect x="284" y="196" width="260" height="150" rx="6" fill="#CFCFCF"/><rect x="564" y="196" width="280" height="150" rx="6" fill="#BDBDBD"/></svg>`;

const screen = document.getElementById("screen");
let ink = [];

const renderDock = () => {
	const s = { ...live, micState: live.issue === "mic" ? "lost" : "" };
	const host = document.getElementById("dock");
	if (!host) return;
	if (s.hidden) {
		host.innerHTML = "";
		document.getElementById("hidden-chip").hidden = false;
		return;
	}
	document.getElementById("hidden-chip").hidden = true;
	host.innerHTML = `${s.pop ? popover(s) : ""}${s.ask ? askCard(s) : ""}${s.issue && !s.issueHidden ? issueCard(s.issue) : ""}${s.draw ? drawStrip(s) : ""}${bar(s)}`;
	screen.classList.toggle("drawing", s.draw);
	screen.querySelector(".ink").style.pointerEvents = s.draw ? "auto" : "none";
};

const renderInk = () => {
	const colours = ["var(--primary)", "var(--danger)", "var(--warning)"];
	screen.querySelector(".ink").innerHTML = ink
		.map((line) => {
			if (line.tool === "square") {
				const [a, b] = [line.points[0], line.points.at(-1)].map((p) =>
					p.split(",").map(Number),
				);
				return `<rect x="${Math.min(a[0], b[0])}" y="${Math.min(a[1], b[1])}" width="${Math.abs(b[0] - a[0])}" height="${Math.abs(b[1] - a[1])}" fill="none" stroke="${colours[line.colour]}" stroke-width="3" stroke-linejoin="round"/>`;
			}
			return `<polyline points="${line.points.join(" ")}" fill="none" stroke="${colours[line.colour]}" stroke-width="${line.tool === "highlighter" ? 14 : 3}" stroke-opacity="${line.tool === "highlighter" ? 0.4 : 1}" stroke-linecap="round" stroke-linejoin="round"/>`;
		})
		.join("");
};

const renderLive = () => {
	document.getElementById("live-tools").innerHTML = `${seg("mode", live.mode, [
		["studio", "Studio", "工作室"],
		["instant", "Instant", "即时"],
	])}
		${seg("mic-state", live.startedMic ? "on" : "off", [
			["on", "With microphone", "有麦克风"],
			["off", "No microphone", "无麦克风"],
		])}
		${seg("issue", live.issue ?? "none", [
			["none", "No issue", "无问题"],
			["mic", "Mic lost", "麦克风断开"],
			["switch", "Switch failed", "切换失败"],
			["storage", "Low storage", "空间不足"],
			["minimized", "Window minimized", "窗口最小化"],
		])}`;
	renderDock();
};

const renderStates = () => {
	const base = {
		mode: live.mode,
		sec: 83,
		paused: false,
		muted: false,
		startedMic: true,
		startedCam: true,
		mic: 1,
		cam: 0,
		pop: null,
		ask: null,
	};
	const cards = [
		["Countdown", "倒计时", { phase: "countdown", count: 3 }],
		["Starting", "正在开始", { phase: "starting" }],
		["Recording", "录制中", {}],
		["Pausing", "正在暂停", { phase: "pausing" }],
		["Paused", "已暂停", { paused: true }],
		["Over an hour", "超过一小时", { sec: 3753 }],
		["Instant, muted", "即时，已静音", { mode: "instant", muted: true }],
		["No microphone", "无麦克风", { startedMic: false }],
		["Saving", "正在保存", { phase: "saving" }],
		["Confirm restart", "确认重新开始", { ask: "restart" }],
		["Microphone lost", "麦克风断开", { issue: "mic", micState: "lost" }],
		["Switch failed", "切换失败", { issue: "switch" }],
		["Low storage", "空间不足", { issue: "storage" }],
		["Window minimized", "窗口最小化", { issue: "minimized" }],
		["Pause failed", "暂停失败", { issue: "pause" }],
		["Can't resume", "无法继续", { issue: "disk", paused: true }],
	];
	document.getElementById("state-grid").innerHTML = cards
		.map(([en, zh, patch]) => {
			const s = { ...base, ...patch };
			return `<div class="state-card"><p class="label">${L(en, zh)}</p><div class="state-stack">${s.ask ? askCard(s) : ""}${s.issue ? issueCard(s.issue, false) : ""}${bar(s)}</div></div>`;
		})
		.join("");
};

const summary = () => {
	const q = {
		balanced: ["Balanced", "均衡"],
		small: ["Smaller", "更小"],
		max: ["Maximum", "最高"],
		custom: ["Custom", "自定义"],
	}[opt.quality];
	const first =
		opt.mode === "studio" ? L(...q) : opt.res === "2160" ? "4K" : `${opt.res}p`;
	const cd = opt.countdown === "0" ? "" : ` · ${opt.countdown} ${L("s", "秒")}`;
	const drawn =
		opt.mode === "instant"
			? `${opt.clicks ? ` · ${L("Click highlight", "点击高亮")}` : ""}${opt.input ? ` · ${L("Show input", "显示操作")}` : ""}`
			: "";
	const fps = opt.mode === "studio" ? opt.fps : opt.instantFps;
	const rate =
		fps === "match"
			? L("Match display", "跟随显示器")
			: L(`${fps} FPS`, `${fps} 帧/秒`);
	return `<span class="tnum">${first}${drawn} · ${rate}${cd}</span>`;
};
const summaryState = () =>
	opt.mode === "instant" && opt.clicks
		? `<span class="sum-state">${icon("mouse-pointer-2", "sm")}</span>`
		: "";

const fpsSegments = (current) => {
	const rates = ["24", "25", "30", "60", "120"];
	if (current !== "match" && !rates.includes(current)) {
		const distance = (rate) => Math.abs(Number(rate) - Number(current));
		const nearest = rates.reduce((best, rate) =>
			distance(rate) < distance(best) ? rate : best,
		);
		rates[rates.indexOf(nearest)] = current;
	}
	return [
		["match", "Match display", "跟随显示器"],
		...rates.map((rate) => [rate, rate]),
	];
};

const optPop = (bottom) => {
	const studio = opt.mode === "studio";
	return `<div class="opt-pop" style="bottom:${bottom}px" role="dialog" aria-label="${pick("Recording options", "录制选项")}">
		<div class="opt-head"><span>${L("Recording options", "录制选项")}</span><button data-opt="toggle" aria-label="${pick("Close", "关闭")}">${icon("x", "sm")}</button></div>
		<div class="opt-row"><span class="grow">${studio ? L("Studio quality", "工作室画质") : L("Instant resolution", "即时录制分辨率")}</span>${
			studio
				? seg("quality", opt.quality, [
						["small", "Smaller", "更小"],
						["balanced", "Balanced", "均衡"],
						["max", "Maximum", "最高"],
						["custom", "Custom", "自定义"],
					])
				: seg("res", opt.res, [
						["720", "720p"],
						["1080", "1080p"],
						["1440", "1440p"],
						["2160", "4K"],
					])
		}</div>
		<div class="opt-row"><span class="grow">${L("Frame rate", "帧率")}</span>${seg(
			studio ? "fps" : "instantFps",
			studio ? opt.fps : opt.instantFps,
			fpsSegments(studio ? opt.fps : opt.instantFps),
		)}</div>
		<div class="opt-row"><span class="grow">${L("Countdown", "倒计时")}</span>${seg(
			"countdown",
			opt.countdown,
			[
				["0", "Off", "关"],
				["3", "3"],
				["5", "5"],
				["10", "10"],
			],
		)}</div>
		${
			studio
				? `<div class="opt-row"><span class="grow">${L("Separate cursor", "单独捕获光标")}</span><button class="switch ${opt.cursor ? "on" : ""}" data-o="cursor" aria-label="${pick("Separate cursor", "单独捕获光标")}"></button></div>
		<div class="opt-row"><span class="grow">${L("Record input", "记录操作输入")}</span><button class="switch ${opt.keys ? "on" : ""}" data-o="keys" aria-label="${pick("Record input", "记录操作输入")}"></button></div>`
				: `<div class="opt-row"><span class="grow">${L("Click highlight", "点击高亮")}</span><button class="switch ${opt.clicks ? "on" : ""}" data-o="clicks" aria-label="${pick("Click highlight", "点击高亮")}"></button></div>
		<div class="opt-row"><span class="grow">${L("Show input", "显示操作")}</span><button class="switch ${opt.input ? "on" : ""}" data-o="input" aria-label="${pick("Show input", "显示操作")}"></button></div>${
			opt.input
				? `<div class="opt-row"><span class="grow">${L("Device", "设备")}</span>${seg(
						"device",
						opt.device,
						[
							["auto", "Automatic", "自动"],
							["keys", "Keyboard and mouse", "键盘和鼠标"],
							["gamepad", "Gamepad", "手柄"],
						],
					)}</div><div class="opt-row"><span class="grow">${L("Preset", "预设")}</span><button class="btn ghost">${opt.device === "gamepad" ? L("Gamepad", "手柄") : L("WASD + mouse", "WASD + 鼠标")}${icon("chevron-down", "sm")}</button></div>
		<div class="opt-row"><span class="grow">${L("Size", "大小")}</span>${seg(
			"size",
			opt.size,
			[
				["40", "Small", "小"],
				["60", "Medium", "中等"],
				["90", "Large", "大"],
			],
		)}</div>
		<div class="opt-row"><span class="grow">${L("Opacity", "不透明度")}</span>${seg(
			"opacity",
			opt.opacity,
			[
				["40", "40%"],
				["60", "60%"],
				["80", "80%"],
				["100", "100%"],
			],
		)}</div>
		<div class="opt-row"><span class="grow">${L("Position", "位置")}</span>${seg(
			"corner",
			opt.corner,
			[
				["tl", "Top left", "左上"],
				["tr", "Top right", "右上"],
				["bl", "Bottom left", "左下"],
				["br", "Bottom right", "右下"],
			],
		)}</div>`
				: ""
		}`
		}
		<div class="opt-row"><span class="grow">${L("Auto-stop, minutes", "自动停止（分钟）")}</span>${seg(
			"autostop",
			opt.autostop,
			[
				["0", "Off", "关"],
				["5", "5"],
				["15", "15"],
				["30", "30"],
			],
		)}</div>
		<hr style="border:0;border-top:1px solid var(--border);margin:4px 0">
		<button class="opt-more">${L("All recording settings", "全部录制设置")}${icon("chevron-right", "sm")}</button></div>`;
};

const renderOptions = () => {
	const { mode, open } = opt;
	const start = L("Start recording", "开始录制");
	const shotTitle = pick("Screenshot this display", "截取这个显示器");
	const inputKey = mode === "instant" ? "input" : "keys";
	const inputSwitch = `<button class="rb-btn sum-input ${inputOn(mode) ? "on" : ""}" data-o="${inputKey}" role="switch" aria-checked="${inputOn(mode)}" title="${inputTitle(mode)}" aria-label="${inputTitle(mode)}">${icon("keyboard")}</button>`;
	const middle = `<button class="sum ${open ? "on" : ""}" data-opt="toggle" title="${pick("Recording options", "录制选项")}">${icon("sliders-horizontal")}${summaryState()}<span class="sum-tip">${summary()}</span></button>${inputSwitch}<span class="grow"></span>`;
	document.getElementById("opt-stage").innerHTML =
		`<div class="win" style="height:386px">
		<div class="titlebar"><span class="mark"></span><span>FrameEver</span></div>
		<div class="rec-main">
			<div class="seg block" data-seg="opt-mode">${[
				["studio", "clapperboard", "Studio", "工作室"],
				["instant", "zap", "Instant", "即时"],
			]
				.map(
					([id, ic, en, zh]) =>
						`<button class="${mode === id ? "on" : ""}" data-v="${id}">${icon(ic, "sm")}${L(en, zh)}</button>`,
				)
				.join("")}</div>
			<div class="targets">${[
				["monitor", "Display", "显示器"],
				["app-window", "Window", "窗口"],
				["scan", "Area", "区域"],
			]
				.map(
					([ic, en, zh], i) =>
						`<button class="${i === 0 ? "on" : ""}">${icon(ic, "lg")}${L(en, zh)}</button>`,
				)
				.join("")}</div>
			<div class="device">${icon("webcam")}<span class="grow">${L("Camera", "摄像头")}</span><em>${L("No camera", "无摄像头")}</em>${icon("chevron-down", "sm")}</div>
			<div class="device">${icon("mic")}<span class="grow">${L("Microphone", "麦克风")}</span><em>${L("Default", "默认")}</em>${icon("chevron-down", "sm")}</div>
			<div class="device">${icon("volume-2")}<span class="grow">${L("System audio", "系统声音")}</span><span class="switch on"></span></div>
			<div class="start-row"><button class="btn primary tall">${FE.recordGlyph()}${start}</button><button class="btn tall shot" title="${shotTitle}" aria-label="${shotTitle}">${icon("image")}</button></div>
		</div>
		<div class="rec-foot" style="margin-top:auto"><button class="btn ghost icon" title="${pick("Settings", "设置")}">${icon("settings")}</button>${middle}<button class="btn ghost">${L("Library", "资源库")}${icon("chevron-right")}</button></div>
		${open ? optPop(48) : ""}
	</div>`;
};

const table = (id, head, rows) => {
	document.getElementById(id).innerHTML =
		`<table class="inv"><thead><tr>${head.map(([en, zh]) => `<th>${L(en, zh)}</th>`).join("")}</tr></thead><tbody>${rows.map((row) => `<tr>${row.map((cell, i) => `<td class="${i ? "dim" : ""}">${Array.isArray(cell) ? L(...cell) : cell}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
};

const copy = () => {
	const text = {
		"t-live": ["Recording bar", "录制控制条"],
		"l-live": [
			"Runs for real: the timer counts, and Pause, Options, Restart, Delete, Chapter mark, Draw, Input display and Hide all work. Stop comes first with the time beside it, then the actions. The bar never takes focus from what you're recording, and it is left out of the video.",
			"下面可以真的操作：计时在走，暂停、选项、重新开始、删除、章节标记、画笔、操作显示和隐藏都能点。停止在最前，时间紧跟其后，然后是各项操作。控制条不会抢走被录内容的焦点，也不会出现在视频里。",
		],
		"t-states": ["Every state", "所有状态"],
		"l-states": [
			"These follow the mode chosen above. Stop is the bar's one solid blue button, with the app icon's white ring and navy gap around a red square, so it pairs with Start recording. Red appears on the recording dot, Stop's square, muted, Delete and errors. Amber means paused or a warning. Green means the microphone is live. Studio shows a level only, because its microphone is an editable track and muted spans would bake in silence. Instant can mute. Studio adds a flag after Delete that drops a chapter mark at the current recorded time; the marks in this take are counted on its corner, it lights for a moment after each one, and Settings → General can play a quiet sound. The keyboard button after Draw is the input display switch. It lights while on and its tooltip names the state. In Instant it shows or hides the keys and mouse in the video from that moment on, even if the recording started with it off (Windows). In Studio it starts or stops saving the keys and clicks into the project from that moment, even if the recording started with it off; what is pressed while it is off is never stored, so a password can be typed in peace, and the editor's key layer shows only the spans that were on. Either way the choice is saved and the next recording starts with it, and the same button sits in the compact window's footer for choosing before you start. Everything else is the same in both modes.",
			"这些状态跟随上面选的模式。停止是控制条上唯一的实色蓝按钮，用应用图标的白环和海军蓝间隙托住红方块，和开始录制成一对。红色用在录制点、停止的方块、静音、删除和错误上。琥珀色表示暂停或警告。绿色表示麦克风正在收音。工作室只显示音量，因为麦克风是可编辑的轨道，中途静音会把静音写死。即时可以静音。工作室在删除后面多一个旗子，在当前录制时间打一个章节标记；角上数着这次录制的标记数，每打一个会亮一下，设置 → 通用里可以开一声轻提示音。录制条上画笔后面的键盘按钮是操作显示开关：开着时亮起，提示里写明当前状态。即时模式下，点它立刻在视频里显示或隐藏按键和鼠标，即使开始录制时是关着的（Windows）。工作室模式下，点它从这一刻起开始或停止把按键和点击存进项目，即使开始录制时是关着的；关着的时候按下的键不会被存下来，输入密码也放心，编辑器里的按键层只显示开着的那几段。无论哪种，选择都会保存，下次录制沿用；紧凑窗口底栏有同样的按钮，开始前就能选。其余两种模式相同。",
		],
		"t-options": ["Recording options before you start", "开始前的录制选项"],
		"l-options": [
			"The compact window already holds source, camera, microphone and system audio, so the popover carries only what lives on the Recording settings page, with the same names, in the order they are used: quality, frame rate (each mode keeps its own), countdown, then the mode's own options (Studio: separate cursor and record input; Instant: click highlight and show input with its device, preset, size, opacity and corner), then auto-stop. Studio quality uses the summary's short names and adds Custom, which records at the bitrate set in Settings; the slider stays there. A frame rate only Settings offers (144, 165 or 240 FPS on macOS) takes the nearest segment's place, so the current one is always selected. The preset list holds gamepad presets while the device is Gamepad and keyboard presets otherwise. Size and opacity are steps here and sliders in Settings; the corner here is one of four, and Settings places the display anywhere. It opens from an icon button in the footer, so the window stays 386 px. The button's tooltip reads the whole setting (quality or resolution, frame rate, countdown). For Instant, a pointer icon sits beside it while click highlight is on, because it changes what the video contains. A keyboard button follows it in both modes and switches the mode's input setting (Show input in Instant, Record input in Studio); it lights while on, its tooltip names the state, and the choice is saved for the next recording. All recording settings opens the Studio or Instant page of the settings window. The button replaces the item count, which the library shows anyway. Open it with Tab and Enter, close it with Esc. The recording mode is Studio or Instant only. A screenshot is its own button beside Start recording: it captures the chosen source at once and takes none of these options.",
			"紧凑窗口已经有来源、摄像头、麦克风和系统声音，所以这个浮层只放设置“录制”页里的项目，名称完全一致，按使用顺序排：画质、帧率（两种模式各有一个）、倒计时，然后是这个模式自己的选项（工作室：单独捕获光标和记录操作输入；即时：点击高亮、显示操作及其设备、预设、大小、不透明度和角落），最后是自动停止。工作室画质用摘要里的短名，并多一个“自定义”，按设置里定的码率录制，滑块只在设置里。只有设置里才有的帧率（macOS 上的 144、165、240 帧/秒）会顶替最接近的那一段，所以当前帧率总有一段选中。设备选“手柄”时预设列表列手柄预设，否则列键盘预设。大小和不透明度在这里是几档，在设置里是滑块；这里的位置只有四个角，设置里可以放到任意位置。它从底栏的图标按钮打开，所以窗口保持 386 px。按钮的悬停提示写出完整设置（画质或分辨率、帧率、倒计时）。即时模式下，点击高亮开着时，按钮旁边有一个指针图标，因为它会改变视频的内容。后面两种模式都有一个键盘按钮，切换当前模式的操作设置（即时是显示操作，工作室是记录操作输入）；开着时亮起，悬停提示写明状态，选择保存给下次录制。“全部录制设置”打开设置窗口的工作室页或即时页。这个按钮替换的是条目数，资源库里本来就有。Tab 加 Enter 打开，Esc 关闭。录制模式只有工作室和即时。截图是“开始录制”旁边单独的按钮：点一下就截取当前选的来源，不受这些选项影响。",
		],
		"t-keys": ["Keyboard", "键盘"],
		"l-keys": [
			"Global shortcuts work while you're in another app. The new focus shortcut reaches every other control: it moves focus to the bar, and Esc hands it back to the app you were recording. Inside the bar it follows the WAI-ARIA toolbar pattern. Ctrl+K stays out of the bar, as decided in Command palette; the palette in the main window still lists Stop, Pause and Restart.",
			"全局快捷键在其他应用里也能用。新增的聚焦快捷键覆盖其余所有按钮：它把焦点移到控制条，Esc 再还给被录的应用。控制条内部按 WAI-ARIA 工具栏模式。Ctrl+K 不进控制条，这是命令面板那张票定的；主窗口的命令面板仍列出停止、暂停和重新开始。",
		],
		"t-inv": ["Where everything went", "每个功能的去向"],
		"l-inv": [
			"Compared with our bar, upstream's latest GPUI bar and its last Tauri bar (removed in e4f4ca9bc), which had the recording settings menu the GPUI version left as a TODO.",
			"对照了我们的控制条、上游最新的 GPUI 控制条，以及上游最后一版 Tauri 控制条（在 e4f4ca9bc 删除）。Tauri 版有录制设置菜单，GPUI 版只留了 TODO。",
		],
		"t-add": ["Added from other products", "从其他产品加入"],
		"l-add": [
			"Open-source and popular recorders already have these, so they go in unless the cost says otherwise.",
			"这些开源和热门录屏软件已经有了，除非代价不合算，否则都加入。",
		],
		"t-ref": ["What this is built on", "这份设计的依据"],
		"l-ref": [
			"Our own decisions come first, then primary sources.",
			"先看我们自己的决定，再看一手资料。",
		],
	};
	for (const [id, pair] of Object.entries(text))
		document.getElementById(id).innerHTML = L(...pair);
	table(
		"keys",
		[
			["Action", "操作"],
			["Key", "按键"],
			["Where", "范围"],
		],
		[
			[
				["Stop", "停止"],
				keys("Ctrl", "Shift", "S"),
				["Global, already exists", "全局，已有"],
			],
			[
				["Pause or resume", "暂停或继续"],
				keys("Ctrl", "Shift", "P"),
				["Global, already exists", "全局，已有"],
			],
			[
				["Restart", "重新开始"],
				["Not set", "未设置"],
				["Global, already exists", "全局，已有"],
			],
			[
				["Focus recording controls", "聚焦录制控制条"],
				keys("Ctrl", "Shift", "Space"),
				[
					"Global, new. Registered only while recording",
					"全局，新增。只在录制时注册",
				],
			],
			[
				["Hide or show controls", "隐藏或显示控制条"],
				keys("Ctrl", "Shift", "H"),
				[
					"Global, new. Registered only while recording",
					"全局，新增。只在录制时注册",
				],
			],
			[
				["Mute", "静音"],
				["Not set", "未设置"],
				["Global, new. Instant only", "全局，新增。仅即时"],
			],
			[
				["Push to talk", "按住说话"],
				["Not set", "未设置"],
				["Global, new. Instant only", "全局，新增。仅即时"],
			],
			[
				["Add chapter mark", "添加章节标记"],
				["Not set", "未设置"],
				["Global, new. Studio only", "全局，新增。仅工作室"],
			],
			[
				["Draw on screen", "屏幕画笔"],
				["Not set", "未设置"],
				[
					"Global, new. Registered only while recording",
					"全局，新增。只在录制时注册",
				],
			],
			[
				["Move between controls", "在按钮间移动"],
				`${keys("←")} ${keys("→")} ${keys("Home")} ${keys("End")}`,
				["Inside the bar", "控制条内"],
			],
			[
				["Press the control", "按下按钮"],
				`${keys("Enter")} ${keys("Space")}`,
				["Inside the bar", "控制条内"],
			],
			[
				["Close the popover, then leave the bar", "关闭浮层，再离开控制条"],
				keys("Esc"),
				["Inside the bar", "控制条内"],
			],
			[
				["Pen, highlighter, arrow, rectangle", "画笔、荧光笔、箭头、矩形"],
				`${keys("P")} ${keys("H")} ${keys("A")} ${keys("R")}`,
				["While drawing", "画笔模式中"],
			],
			[
				["Straight line, arrow at 45°, square", "直线、45° 箭头、正方形"],
				["Hold Shift while dragging", "拖动时按住 Shift"],
				["While drawing", "画笔模式中"],
			],
			[
				["Drawing in a window recording", "窗口录制中的画笔"],
				[
					"Off: a window capture does not see the overlay",
					"不可用：窗口捕获看不到覆盖层",
				],
				[
					"The button stays, turned off. Camera only recordings have no button",
					"按钮保留但不可用。仅摄像头录制没有这个按钮",
				],
			],
		],
	);
	table(
		"inv",
		[
			["Capability", "功能"],
			["Today", "现状"],
			["In this design", "这份设计"],
		],
		[
			[
				["Stop, elapsed time", "停止、计时"],
				["Ours: one red button", "我们：同一个红色按钮"],
				[
					"Stop stays first, beside the time, as its own blue button with the app icon's ring and a red square, so a click on the time can't end the take",
					"停止留在最前、紧挨时间，是单独的蓝底按钮，带图标同款圆环和红方块，点时间不会误停",
				],
			],
			[
				["Timer past an hour", "超过一小时的计时"],
				["Ours shows 62:33; upstream fixed it", "我们显示 62:33；上游已修"],
				["1:02:33, port upstream's format", "1:02:33，移植上游格式"],
			],
			[
				["Microphone level, Instant mute", "麦克风音量、即时静音"],
				["Ours and upstream", "我们和上游都有"],
				[
					"Kept. The level is green, muted is red",
					"保留。音量用绿色，静音用红色",
				],
			],
			[
				["Pause, pending and unconfirmed", "暂停、等待中和未确认"],
				["Ours", "我们有"],
				["Kept; paused now shows the time too", "保留；暂停时同时显示时间"],
			],
			[
				["Restart, Delete", "重新开始、删除"],
				[
					"Windows dialog, which takes focus and can land in the video",
					"Windows 对话框，会抢焦点，还可能录进视频",
				],
				[
					"A card above the bar, using the confirmation pattern in the copy guide",
					"控制条上方的卡片，按文案规范的确认格式",
				],
			],
			[
				["Recording settings", "录制设置"],
				[
					"Ours and upstream GPUI: disabled gear",
					"我们和上游 GPUI：灰掉的齿轮",
				],
				["Options popover", "录制选项浮层"],
			],
			[
				["Show camera preview", "显示摄像头预览"],
				["Tauri had it, GPUI lost it", "Tauri 有，GPUI 丢了"],
				["Switch in the popover", "浮层里的开关"],
			],
			[
				["Switch microphone or camera mid-take", "录制中换麦克风或摄像头"],
				["Tauri had it, GPUI lost it", "Tauri 有，GPUI 丢了"],
				[
					"Popover. A device not used at the start stays off for this take",
					"浮层。开始时没用的设备本次保持关闭",
				],
			],
			[
				["Failed device switch", "设备切换失败"],
				["The recording paused and stayed paused", "录制暂停并保持暂停"],
				[
					"The warning card names the device; the recording carries on with the device it had",
					"警告卡片写出设备名；录制用原来的设备继续",
				],
			],
			[
				["Device disconnected warnings", "设备断开提示"],
				[
					"Tauri had them; not in our session code",
					"Tauri 有；我们的 session 代码里没有",
				],
				["Warning button and card above the bar", "警告按钮和控制条上方的卡片"],
			],
			[
				["Error and low storage", "错误和空间不足"],
				["Ours: banner above the bar", "我们：控制条上方的横幅"],
				[
					"Dismissible card; the warning button brings it back. Raw causes sit behind Details, with Export logs",
					"卡片可关闭，警告按钮可再打开。原始错误放在详情中，并可导出日志",
				],
			],
			[
				["Window fits its issue", "窗口随提示调整大小"],
				[
					"Upstream fixed it; ours keeps a 150 px window that blocks clicks above the bar",
					"上游已修；我们的窗口固定 150 px，挡住控制条上方的点击",
				],
				[
					"Grow only for visible cards, keeping the bar inside the display work area",
					"只为可见卡片增高，控制条保持在显示器工作区内",
				],
			],
			[
				["Countdown in the bar, cancel", "控制条内倒计时、取消"],
				["Ours and Tauri", "我们和 Tauri 都有"],
				[
					"Kept here; the full-screen countdown belongs to Area picker and countdown",
					"这里保留；全屏倒计时归区域选择和倒计时那张票",
				],
			],
			[
				["Drag anywhere", "随意拖动"],
				["Ours: handle on the right", "我们：手柄在右侧"],
				[
					"Handle on the left; remember the bar position and fit it when displays change",
					"手柄移到左侧；记住控制条位置，显示器变化时限制在工作区内",
				],
			],
			[
				["Quality link on the mode panel", "模式面板的画质链接"],
				["Opens Settings", "打开设置"],
				[
					"Options popover, with a link to all settings",
					"录制选项浮层，内有全部设置入口",
				],
			],
			[
				["Maximum recording limit", "最长录制限制"],
				["Tauri only", "仅 Tauri"],
				["Dropped: an account limit", "去掉：这是账号限制"],
			],
		],
	);
	table(
		"add",
		[
			["Feature", "功能"],
			["Who has it", "谁有"],
			["Cost", "代价"],
			["Recommendation", "建议"],
		],
		[
			[
				["Hide controls", "隐藏控制条"],
				"Screen Studio, Screenity, Loom",
				["Small", "小"],
				["Add", "加入"],
			],
			[
				["Focus shortcut", "聚焦快捷键"],
				["Needed for the keyboard floor", "键盘底线需要"],
				[
					"Small; the bar accepts focus only on this shortcut",
					"小；控制条只在这个快捷键下接受焦点",
				],
				["Add", "加入"],
			],
			[
				["Remembered position", "记住位置"],
				"Screenity",
				["Small", "小"],
				["Add", "加入"],
			],
			[
				["Draw on screen", "屏幕画笔"],
				"Screenity, Loom",
				[
					"Medium: a new overlay window per display. Strokes are recorded into the video and can't be edited later",
					"中：每个显示器一个新覆盖窗口。笔迹直接录进画面，事后不能修改",
				],
				["Add", "加入"],
			],
			[
				["Auto-stop after a set time", "定时自动停止"],
				"ShareX",
				["Small; a row in the options popover", "小；选项浮层加一行"],
				["Add", "加入"],
			],
			[
				["Click highlight in Instant", "即时录制的点击高亮"],
				"ShareX, Screenity",
				[
					"Medium: Instant has no editor, so it's baked in while capturing. A switch in the options popover",
					"中：即时没有编辑器，要在采集时写入。选项浮层里的开关",
				],
				["Add", "加入"],
			],
			[
				["Push to talk", "按住说话"],
				"Screenity",
				[
					"Small: reuses Instant mute. A setting on the Shortcuts page",
					"小：复用即时静音。放在快捷键页",
				],
				["Add", "加入"],
			],
			[
				["Chapter markers", "章节标记"],
				"OBS Studio",
				[
					"Medium: Studio only, a shortcut and a flag on the bar, a new field in frameever.json, marks on the timeline and a Chapter marks panel in the editor",
					"中：仅工作室，一个快捷键和控制条上的旗子，frameever.json 加字段，时间轴加标记，编辑器加章节标记面板",
				],
				["Add", "加入"],
			],
			[
				["Blur page elements", "模糊页面元素"],
				"Screenity",
				[
					"Reads web pages, so it can't work on a desktop recorder",
					"依赖网页结构，桌面录屏做不到",
				],
				["Leave out", "不加"],
			],
		],
	);
	table(
		"refs",
		[
			["Source", "来源"],
			["What it decided here", "决定了什么"],
		],
		[
			[
				'<a href="https://github.com/AniBullet/FrameEver/issues/28">Visual direction</a>',
				[
					"The chosen Klein Field bar is the starting point; the owner moved Stop back to the front, beside the time, on 2026-11-16",
					"选定的克莱因场控制条是起点；2026-11-16 所有者把停止移回最前，紧挨时间",
				],
			],
			[
				'<a href="https://github.com/AniBullet/FrameEver/issues/54">Settings window design</a>, <code>docs/design/index.html</code>',
				[
					"Klein blue allowlist, neutral selection, border weights, no shadows, 20 px radius for recording controls and concentric inner radii",
					"蓝色白名单、中性选中、边框档位、无阴影、控制条 20 px 圆角和同心内圆角",
				],
			],
			[
				'<a href="https://github.com/AniBullet/FrameEver/blob/main/docs/copy-style.md">Copy style</a>',
				[
					"Tooltips are a name plus a shortcut; confirmations are a question, a consequence, a verb and Cancel; errors start with Couldn't",
					"提示只写名称和快捷键；确认是问题、后果、动词和取消；错误用“无法”开头",
				],
			],
			[
				'<a href="https://github.com/AniBullet/FrameEver/blob/main/docs/brand/app-icon.md">App icon</a>',
				[
					"The record button stays red, and red on Klein needs a white ring and a navy gap to be seen, so Start and Stop reuse the icon's construction",
					"录制键保持红色，而红色放在克莱因蓝上要靠白环和海军蓝间隙才看得清，所以开始和停止都沿用图标的结构",
				],
			],
			[
				'<a href="https://github.com/AniBullet/FrameEver/issues/53">Command palette</a>',
				["Ctrl+K stays out of the bar", "Ctrl+K 不进控制条"],
			],
			[
				'<a href="https://www.w3.org/WAI/ARIA/apg/patterns/toolbar/">WAI-ARIA toolbar pattern</a>',
				[
					"Arrow keys inside, one Tab stop",
					"内部用方向键，整条只占一个 Tab 位",
				],
			],
			[
				"GPUI Kit",
				[
					"button, tooltip, kbd, popover, select, switch. The bar itself stays our own platform window, like the other overlays",
					"button、tooltip、kbd、popover、select、switch。控制条本身仍是我们自己的平台窗口，和其他覆盖层一样",
				],
			],
			[
				["Upstream Cap", "上游 Cap"],
				[
					"The settings menu and issue panel from its last Tauri bar; hours and window fit from its GPUI bar",
					"最后一版 Tauri 控制条的设置菜单和问题面板；GPUI 版的小时显示和窗口贴合",
				],
			],
			[
				'<a href="https://www.screen.studio/guide/managing-recording-in-progress">Screen Studio</a>',
				[
					"Finish, Pause, Restart and Delete on one widget; hide it; left out of the video",
					"完成、暂停、重来、删除放在一个控件上；可隐藏；不录进视频",
				],
			],
			[
				'<a href="https://screenity.io/help/recording/how-to-pause-or-resume-a-recording">Screenity</a>',
				[
					"Grip, remembered position, confirm before discarding, drawing tools",
					"抓手、记住位置、放弃前确认、画笔工具",
				],
			],
			[
				'<a href="https://support.atlassian.com/loom/docs/hide-the-recording-controls/">Loom</a>',
				["Keyboard use once the controls are hidden", "隐藏后用键盘操作"],
			],
			[
				'<a href="https://github.com/ShareX/ShareX/blob/develop/ShareX/TaskSettings.cs">ShareX</a>',
				["Fixed-length recording, mouse highlight", "固定时长录制、鼠标高亮"],
			],
		],
	);
};

const renderAll = () => {
	renderLive();
	renderStates();
	renderOptions();
	copy();
};

const act = (a, value) => {
	if (a === "pause") live.paused = !live.paused;
	if (a === "stop")
		Object.assign(live, {
			sec: 0,
			paused: false,
			pop: null,
			draw: false,
			marks: 0,
		});
	if (a === "mute") live.muted = !live.muted;
	if (a === "pop") Object.assign(live, { pop: !live.pop, open: null });
	if (a === "open-mic") live.open = live.open === "mic" ? null : "mic";
	if (a === "open-cam") live.open = live.open === "cam" ? null : "cam";
	if (a === "pick-mic") Object.assign(live, { mic: Number(value), open: null });
	if (a === "pick-cam") Object.assign(live, { cam: Number(value), open: null });
	if (a === "preview") live.preview = !live.preview;
	if (a === "hide") Object.assign(live, { hidden: true, pop: null });
	if (a === "show") live.hidden = false;
	if (a === "ask-restart") Object.assign(live, { ask: "restart", pop: null });
	if (a === "ask-delete") Object.assign(live, { ask: "delete", pop: null });
	if (a === "ask-no") live.ask = null;
	if (a === "ask-yes")
		Object.assign(live, { ask: null, sec: 0, paused: false });
	if (a === "draw") Object.assign(live, { draw: !live.draw, pop: null });
	if (a === "mark") live.marks += 1;
	if (a === "input") {
		const key = live.mode === "instant" ? "input" : "keys";
		opt[key] = !opt[key];
		renderOptions();
		renderStates();
	}
	if (a === "tool") live.tool = value;
	if (a === "colour") live.colour = Number(value);
	if (a === "undo-ink") {
		ink.pop();
		renderInk();
	}
	if (a === "clear-ink") {
		ink = [];
		renderInk();
	}
	if (a === "dismiss") live.issueHidden = true;
	if (a === "issue") live.issueHidden = !live.issueHidden;
	renderDock();
};

document.addEventListener("click", (event) => {
	const segment = event.target.closest("[data-seg] button");
	if (segment) {
		const name = segment.closest("[data-seg]").dataset.seg;
		const v = segment.dataset.v;
		if (name === "mode") {
			live.mode = v;
			live.muted = false;
			renderLive();
			renderStates();
		}
		if (name === "mic-state") {
			live.startedMic = v === "on";
			renderLive();
		}
		if (name === "issue") {
			live.issue = v === "none" ? null : v;
			live.issueHidden = false;
			renderLive();
		}
		if (name === "opt-mode") {
			opt.mode = v;
			renderOptions();
		}
		if (
			[
				"quality",
				"res",
				"fps",
				"instantFps",
				"countdown",
				"autostop",
				"device",
				"size",
				"opacity",
				"corner",
			].includes(name)
		) {
			opt[name] = v;
			renderOptions();
		}
		return;
	}
	const toggle = event.target.closest("[data-opt]");
	if (toggle) {
		opt.open = !opt.open;
		renderOptions();
		return;
	}
	const sw2 = event.target.closest("[data-o]");
	if (sw2) {
		opt[sw2.dataset.o] = !opt[sw2.dataset.o];
		renderOptions();
		renderDock();
		renderStates();
		return;
	}
	const action = event.target.closest("#screen [data-a]");
	if (action && !action.disabled) act(action.dataset.a, action.dataset.v);
});

document.addEventListener("keydown", (event) => {
	const inBar = event.target.closest?.("#screen");
	if (event.key === "Escape") {
		if (live.pop || live.ask) {
			Object.assign(live, { pop: null, ask: null });
			renderDock();
		}
		if (opt.open) {
			opt.open = false;
			renderOptions();
		}
		return;
	}
	if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
	const step = event.key === "ArrowLeft" ? -1 : 1;
	if (inBar) {
		const list = [
			...screen.querySelectorAll(
				".rb button:not([disabled]):not([tabindex='-1'])",
			),
		];
		const at = list.indexOf(event.target);
		if (at >= 0) {
			event.preventDefault();
			list[Math.min(list.length - 1, Math.max(0, at + step))].focus();
		}
	}
});

screen.innerHTML = `${wall}<svg class="ink" viewBox="0 0 960 540" preserveAspectRatio="none" aria-hidden="true"></svg><div id="dock" class="dock bottom"></div><div class="hidden-chip" id="hidden-chip" hidden><span>${L("Controls hidden. The tray and Ctrl Shift H bring them back.", "控制条已隐藏。托盘或 Ctrl Shift H 可恢复。")}</span><button class="btn" data-a="show">${L("Show", "显示")}</button></div>`;

const inkLayer = screen.querySelector(".ink");
const inkPoint = (event) => {
	const box = inkLayer.getBoundingClientRect();
	return `${Math.round(((event.clientX - box.left) / box.width) * 960)},${Math.round(((event.clientY - box.top) / box.height) * 540)}`;
};
inkLayer.addEventListener("pointerdown", (event) => {
	ink.push({ points: [inkPoint(event)], colour: live.colour, tool: live.tool });
	inkLayer.setPointerCapture(event.pointerId);
});
inkLayer.addEventListener("pointermove", (event) => {
	if (!event.buttons || !ink.length) return;
	ink[ink.length - 1].points.push(inkPoint(event));
	renderInk();
});

setInterval(() => {
	if (live.paused) return;
	live.sec += 1;
	for (const node of screen.querySelectorAll("[data-time]"))
		node.textContent = fmt(live.sec);
}, 1000);
setInterval(() => {
	for (const bar of screen.querySelectorAll(".rb-meter b"))
		bar.style.width = `${live.paused ? 0 : 20 + Math.random() * 60}%`;
}, 140);

shell({
	here: "recording-controls",
	depth: 1,
	sections: [
		["live", "Bar", "控制条"],
		["states", "States", "状态"],
		["options", "Options", "选项"],
		["keyboard", "Keyboard", "键盘"],
		["inventory", "Everything", "去向"],
		["additions", "Additions", "新增"],
		["references", "References", "参考"],
	],
});
renderAll();
onChange(renderAll);
