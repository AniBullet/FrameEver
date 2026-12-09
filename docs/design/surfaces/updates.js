const { L, icon, pick, shell, onChange } = FE;

const s = { state: "available", policy: "manual" };
const NEW = "1.2.0";
const NOW = "1.1.4";
const PERCENT = 42;

const states = [
	["available", "Available", "有新版本"],
	["downloading", "Downloading", "下载中"],
	["ready", "Ready", "已就绪"],
	["installing", "Installing", "安装中"],
	["failed", "Failed", "失败"],
	["current", "Up to date", "已是最新"],
];

const ring = (percent) => {
	const r = 5.5;
	const length = 2 * Math.PI * r;
	return `<svg class="ring" viewBox="0 0 14 14" aria-hidden="true"><circle class="track" cx="7" cy="7" r="${r}"/><circle class="fill" cx="7" cy="7" r="${r}" stroke-dasharray="${(length * percent) / 100} ${length}"/></svg>`;
};

const pill = () => {
	if (s.state === "available")
		return `<button class="up-pill">${icon("download", "sm")}${L(`${NEW} available`, `${NEW} 可用`)}</button>`;
	if (s.state === "downloading")
		return `<button class="up-pill">${ring(PERCENT)}<span class="tnum">${L(`Downloading ${PERCENT}%`, `正在下载 ${PERCENT}%`)}</span></button>`;
	if (s.state === "ready")
		return `<button class="up-pill">${icon("refresh-cw", "sm")}${L("Restart to update", "重启以更新")}</button>`;
	if (s.state === "installing")
		return `<button class="up-pill">${ring(100)}${L("Installing…", "正在安装…")}</button>`;
	if (s.state === "failed")
		return `<button class="up-pill failed">${icon("triangle-alert", "sm")}${L("Update failed", "更新失败")}</button>`;
	return "";
};

const titleBar = (en, zh) =>
	`<div class="bar-row"><span class="grow">${L(en, zh)}</span>${pill()}<button class="btn ghost icon" aria-label="${pick("Settings", "设置")}">${icon("settings", "sm")}</button></div><div class="up-body"></div>`;

const trayRow = () => {
	if (s.state === "available")
		return `<button><span class="grow">${L(`Update to ${NEW}…`, `更新到 ${NEW}…`)}</span><span class="up-dot"></span></button>`;
	if (s.state === "downloading")
		return `<div class="item status">${ring(PERCENT)}<span class="grow tnum">${L(`Downloading ${NEW} · ${PERCENT}%`, `正在下载 ${NEW} · ${PERCENT}%`)}</span></div>`;
	if (s.state === "ready")
		return `<button><span class="grow">${L(`Restart to update to ${NEW}`, `重启以更新到 ${NEW}`)}</span><span class="up-dot"></span></button>`;
	if (s.state === "installing")
		return `<div class="item status">${ring(100)}<span class="grow">${L(`Installing ${NEW}…`, `正在安装 ${NEW}…`)}</span></div>`;
	if (s.state === "failed")
		return `<button><span class="grow">${L("Update failed · Try again", "更新失败 · 再试一次")}</span></button>`;
	return "";
};

const tray = () => {
	const row = trayRow();
	return `<div class="up-tray"><span class="up-tray-icon">${row && s.state !== "installing" && s.state !== "downloading" ? `<i></i>` : ""}</span><small>${L("Tray icon", "托盘图标")}</small></div><div class="menu" role="menu">${row ? `${row}<hr>` : ""}<button><span class="grow">${L("New recording", "新录制")}</span></button><button><span class="grow">${L("Open library", "打开资源库")}</span></button><button><span class="grow">${L("Settings", "设置")}</span></button></div>`;
};

const sidebar = () => {
	const badge =
		s.state === "available" || s.state === "ready" || s.state === "failed"
			? `<span class="badge klein" style="margin-left:auto">1</span>`
			: "";
	return `<div class="menu up-nav"><button><span class="grow">${L("General", "通用")}</span></button><button><span class="grow">${L("Shortcuts", "快捷键")}</span></button><button class="on"><span class="grow">${L("About", "关于")}</span>${badge}</button></div>`;
};

const toast = () =>
	`<div class="up-toast"><b>FrameEver</b><span>${
		s.state === "ready"
			? L(
					`Version ${NEW} is ready. Restart to update.`,
					`${NEW} 版本已就绪，重启即可更新。`,
				)
			: L(`Version ${NEW} is available.`, `${NEW} 版本已发布。`)
	}</span><small>${L("Click to see what's new", "点击查看更新内容")}</small></div>`;

const notes = () =>
	`<div class="up-notes"><b>${L(`What's new in ${NEW}`, `${NEW} 更新内容`)}</b><ul><li>${L("Library: open an export with the default app", "资源库：用默认应用打开导出文件")}</li><li>${L("Compression shows its queue in the library toolbar", "压缩队列显示在资源库工具栏")}</li><li>${L("Fixed: update prompt hidden behind other windows", "修复：更新提示被其他窗口挡住")}</li></ul><a class="link">${L("Full changelog", "完整更新日志")}${icon("external-link", "sm")}</a></div>`;

const panelBody = (state) => {
	if (state === "available")
		return `${notes()}<div class="up-acts"><button class="btn ghost">${L("Skip this version", "跳过此版本")}</button><span class="grow"></span><button class="btn">${L("Remind me later", "稍后提醒")}</button><button class="btn primary">${L("Download and install", "下载并安装")}</button></div>`;
	if (state === "downloading")
		return `${notes()}<div class="up-progress"><div class="line tnum"><span class="grow">${L(`Downloading · ${PERCENT}% · 38 of 91 MB`, `正在下载 · ${PERCENT}% · 38/91 MB`)}</span><button class="btn ghost">${L("Cancel", "取消")}</button></div><div class="progress"><i style="width:${PERCENT}%"></i></div></div><div class="up-acts"><span class="grow"></span><button class="btn">${L("Hide", "隐藏")}</button></div>`;
	if (state === "ready")
		return `${notes()}<div class="up-acts"><span class="hint">${L("Your recordings and projects are kept.", "录制和项目不受影响。")}</span><span class="grow"></span><button class="btn">${L("Later", "稍后")}</button><button class="btn primary">${L("Restart to update", "重启以更新")}</button></div>`;
	if (state === "installing")
		return `<div class="up-progress"><div class="line"><span class="grow">${L(`Installing ${NEW}… FrameEver reopens by itself.`, `正在安装 ${NEW}…FrameEver 会自动重新打开。`)}</span></div><div class="progress"><i style="width:100%"></i></div></div>`;
	if (state === "failed")
		return `<div class="up-error">${icon("triangle-alert", "sm")}<span>${L("Couldn't download the update. Check your connection and try again.", "无法下载更新。检查网络后再试一次。")}</span></div><div class="up-acts"><a class="link">${L("Download from GitHub", "从 GitHub 下载")}${icon("external-link", "sm")}</a><span class="grow"></span><button class="btn">${L("Close", "关闭")}</button><button class="btn primary">${L("Try again", "再试一次")}</button></div>`;
	return `<div class="up-current">${icon("circle-check", "sm")}<span>${L(`FrameEver ${NOW} is the newest version.`, `FrameEver ${NOW} 已是最新版本。`)}</span></div><div class="up-acts"><span class="grow"></span><button class="btn">${L("Close", "关闭")}</button></div>`;
};

const panel = (state) =>
	`<div class="up-panel" role="dialog"><header><b>${state === "current" ? L("FrameEver is up to date", "FrameEver 已是最新版本") : L(`FrameEver ${NEW}`, `FrameEver ${NEW}`)}</b><small class="tnum">${state === "current" ? L(`Checked just now · Stable`, `刚刚检查 · 正式版`) : L(`You have ${NOW} · Stable · 28 Nov 2026`, `当前 ${NOW} · 正式版 · 2026-11-28`)}</small><button class="btn ghost icon" aria-label="${pick("Close", "关闭")}">${icon("x", "sm")}</button></header>${panelBody(state)}</div>`;

const policies = [
	["auto", "Auto", "自动"],
	["manual", "Ask first", "先询问"],
	["never", "Never", "从不"],
];

const policyHint = {
	auto: [
		"Downloads new versions in the background, then shows Restart to update.",
		"在后台下载新版本，下载好后提示重启以更新。",
	],
	manual: [
		"Shows when a new version is out. Nothing downloads until you choose to.",
		"有新版本时提示你，你选了才下载。",
	],
	never: [
		"Doesn't check by itself. Use Check for updates.",
		"不自动检查，需要时点“检查更新”。",
	],
};

const versionAction = () => {
	if (s.state === "downloading")
		return `<span class="hint tnum">${L(`Downloading ${NEW}… ${PERCENT}%`, `正在下载 ${NEW}… ${PERCENT}%`)}</span>`;
	if (s.state === "installing")
		return `<span class="hint">${L(`Installing ${NEW}…`, `正在安装 ${NEW}…`)}</span>`;
	if (s.state === "ready")
		return `<button class="btn primary">${L("Restart to update", "重启以更新")}</button>`;
	if (s.state === "available")
		return `<button class="btn">${L(`See ${NEW}`, `查看 ${NEW}`)}</button>`;
	if (s.state === "failed")
		return `<button class="btn">${L("Try again", "再试一次")}</button>`;
	return `<button class="btn">${L("Check for updates", "检查更新")}</button>`;
};

const settingsRows = () =>
	`<div class="up-rows"><div class="up-row"><span class="grow"><b>${L("Version", "版本")}</b><small class="tnum">FrameEver ${NOW}</small></span>${versionAction()}</div><div class="up-row"><span class="grow"><b>${L("Update downloads", "更新下载")}</b><small>${L(...policyHint[s.policy])}</small></span><div class="seg">${policies.map(([v, en, zh]) => `<button class="${s.policy === v ? "on" : ""}" data-policy="${v}">${L(en, zh)}</button>`).join("")}</div></div><div class="up-row"><span class="grow"><b>${L("Update channel", "更新通道")}</b></span><div class="seg"><button class="on">${L("Stable", "正式版")}</button><button>${L("Pre-release", "预发布")}</button></div></div></div>`;

const table = (id, head, list) => {
	const cell = (c) => (Array.isArray(c) ? L(...c) : c);
	document.getElementById(id).innerHTML =
		`<table class="inv"><thead><tr>${head.map((h) => `<th>${L(...h)}</th>`).join("")}</tr></thead><tbody>${list.map((r) => `<tr>${r.map((c) => `<td>${cell(c)}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
};
const text = (id, en, zh) => {
	document.getElementById(id).innerHTML = L(en, zh);
};
const figure = (html, en, zh) =>
	`<figure><div class="place">${html}</div><figcaption>${L(en, zh)}</figcaption></figure>`;

const paint = () => {
	document.getElementById("tools").innerHTML =
		`<div class="tool"><span>${L("State", "状态")}</span><div class="seg" data-tool="state">${states.map(([v, en, zh]) => `<button class="${s.state === v ? "on" : ""}" data-v="${v}">${L(en, zh)}</button>`).join("")}</div></div>`;
	const hidden =
		s.state === "current"
			? L(
					"Nothing shows when there is no update, after Remind me later, or after Skip this version",
					"没有更新、点了“稍后提醒”或“跳过此版本”后，这里什么都不显示",
				)
			: "";
	document.getElementById("place-grid").innerHTML = [
		figure(
			titleBar("FrameEver", "FrameEver"),
			"Main window title bar, left of Settings. Clicking it opens the update panel",
			"主窗口标题栏，设置按钮左边。点它打开更新面板",
		),
		figure(
			titleBar("Library", "资源库"),
			"Library title bar, the same pill",
			"资源库标题栏，同一个标签",
		),
		figure(
			tray(),
			"Tray: a dot on the icon and the first menu row while FrameEver sits in the tray",
			"托盘：FrameEver 待在托盘里时，图标上一个点，菜单第一行",
		),
		figure(
			sidebar(),
			"Settings sidebar: a count on About",
			"设置侧栏：“关于”上的数字",
		),
		figure(
			s.state === "available" || s.state === "ready"
				? toast()
				: `<span class="hint">${L("No notification in this state", "这个状态不发通知")}</span>`,
			"System notification: at most one per version, when a version is found and, with Auto, when it is ready. Clicking it opens the update panel",
			"系统通知：每个版本最多一条，发现新版本时发，“自动”模式下就绪时再发一条。点它打开更新面板",
		),
	].join("");
	if (hidden)
		document
			.getElementById("place-grid")
			.insertAdjacentHTML(
				"afterbegin",
				`<p class="hint up-span">${hidden}</p>`,
			);
	document.getElementById("panel-grid").innerHTML = states
		.map(([v, en, zh]) => figure(panel(v), en, zh))
		.join("");
	document.getElementById("settings-grid").innerHTML = figure(
		settingsRows(),
		"Settings → About. The Version button follows the state above; the description follows the policy you pick",
		"设置 → 关于。版本行的按钮跟着上面的状态变，说明文字跟着选中的下载方式变",
	);
};

const copy = () => {
	text("t-places", "Where an update shows", "更新显示在哪里");
	text(
		"l-places",
		"No dialog pops up by itself. A small pill in the title bar, a dot in the tray and a count in settings say a version is out; each opens the same update panel. Pick a state to see every place change together.",
		"不再自己弹对话框。标题栏的小标签、托盘上的点和设置里的数字告诉你有新版本，点哪个都打开同一个更新面板。选一个状态，看所有位置一起变化。",
	);
	text("t-panel", "Update panel", "更新面板");
	text(
		"l-panel",
		"One small window opened from any indicator, from the tray row or from Settings → About. It says what changed before asking anything. Download and install is the region's one primary button.",
		"从任何提示、托盘那一行或设置 → 关于打开的同一个小窗口。先说改了什么再问你。“下载并安装”是这块区域唯一的主按钮。",
	);
	text("t-settings", "Settings", "设置");
	text(
		"l-settings",
		"The three download policies stay; what changes is what each one means and says. Pick one to read its description.",
		"三档下载方式保留，改的是每档的含义和说明文字。选一档看它的说明。",
	);
	table(
		"policy-table",
		[
			["Policy", "方式"],
			["Scheduled check", "定时检查"],
			["When a version is found", "发现新版本时"],
			["When it is downloaded", "下载好后"],
		],
		[
			[
				["Auto", "自动"],
				["Yes", "是"],
				[
					"Downloads in the background; the pill shows the progress",
					"后台下载，标签显示进度",
				],
				[
					"Pill, tray and one notification say Restart to update",
					"标签、托盘和一条通知提示重启以更新",
				],
			],
			[
				["Ask first (default)", "先询问（默认）"],
				["Yes", "是"],
				[
					"Pill, tray, count and one notification. Nothing downloads",
					"标签、托盘、数字和一条通知，不下载",
				],
				["Pill and tray say Restart to update", "标签和托盘提示重启以更新"],
			],
			[
				["Never", "从不"],
				["No", "否"],
				[
					"Only after Check for updates, which opens the panel",
					"只在点“检查更新”后出现，直接打开面板",
				],
				["As Ask first", "同“先询问”"],
			],
		],
	);
	text("t-rules", "Behaviour", "行为");
	text("l-rules", "What the pictures cannot show.", "图上表现不出来的部分。");
	table(
		"rule-table",
		[
			["Case", "情况"],
			["What happens", "结果"],
		],
		[
			[
				["Remind me later", "稍后提醒"],
				[
					"The pill, dot and count go away until the next launch or the next scheduled check, whichever comes first",
					"标签、点和数字消失，到下次启动或下次定时检查（先到者）再出现",
				],
			],
			[
				["Skip this version", "跳过此版本"],
				[
					"That version number is saved and never shown again by a scheduled check. A newer version shows as usual. Check for updates still shows a skipped version, with Skip this version replaced by a note that it was skipped",
					"记住这个版本号，定时检查不再提示它；更新的版本照常提示。手动“检查更新”仍会显示被跳过的版本，“跳过此版本”换成一行“已跳过”的说明",
				],
			],
			[
				["Check for updates", "检查更新"],
				[
					"Always opens the panel with the result, also Up to date and Failed, so a press is never silent",
					"总是打开面板显示结果，包括“已是最新”和“失败”，按了一定有回应",
				],
			],
			[
				[
					"A recording, export, import or transcription is running",
					"正在录制、导出、导入或转写",
				],
				[
					"The pill still shows; the notification waits until the work ends. Restart to update waits too and says why",
					"标签照常显示；通知等工作结束再发。重启以更新也等，并说明原因",
				],
			],
			[
				["The panel's window is closed while downloading", "下载中关掉面板"],
				["The download goes on; the pill shows it", "下载继续，标签显示进度"],
			],
			[
				["The update channel changes", "切换更新通道"],
				[
					"A download or a ready package from the other channel is dropped, as today; the skipped version is kept per channel",
					"另一个通道的下载或已就绪的安装包作废（同现在）；跳过的版本按通道分别记住",
				],
			],
			[
				["Install when FrameEver quits", "退出时安装"],
				[
					"Not in this design. On Windows the installer can ask for administrator rights, which must not appear while quitting. Restart to update stays the only way to install",
					"这版不做。Windows 安装器可能要管理员确认，不能在退出时冒出来。安装只走“重启以更新”",
				],
			],
			[
				[
					"Why the old prompt seemed to say it downloads by itself (owner report)",
					"为什么旧提示看起来像会自动下载（问题反馈）",
				],
				[
					'With Ask first, a scheduled check opened a system dialog (apps/desktop-gpui/src/updates.rs:546) with no parent window, and on Windows bringing the app forward is a no-op (platform/windows.rs:770). While FrameEver sat in the tray the dialog landed behind other windows and only appeared when the settings window brought the app forward. Its text, "FrameEver will download it in the background…", read as if the download had already started. This design removes that dialog',
					"“先询问”模式下，定时检查弹出一个没有父窗口的系统对话框（apps/desktop-gpui/src/updates.rs:546），Windows 上“把应用拉到前台”是空操作（platform/windows.rs:770）。FrameEver 待在托盘里时，对话框落在其他窗口后面，等打开设置窗口把应用带到前台才露出来。它的文字“帧刻会在后台下载……”读起来像已经开始下载。这个设计去掉了这个对话框",
				],
			],
		],
	);
	text("t-inv", "Where everything went", "功能位置");
	text(
		"l-inv",
		"Every update feature and its place.",
		"每个更新相关功能所在的位置。",
	);
	table(
		"inv-table",
		[
			["Feature", "功能"],
			["Before", "原来"],
			["Now", "现在"],
		],
		[
			[
				["A new version is found", "发现新版本"],
				[
					"Modal system dialog (Download / Not now), often hidden",
					"模态系统对话框（下载 / 以后再说），常被挡住",
				],
				[
					"Title bar pill, tray dot and row, About count, one notification",
					"标题栏标签、托盘点和菜单行、“关于”数字、一条通知",
				],
			],
			[
				["What changed", "更新内容"],
				[
					"Settings → About → Changelog, after updating",
					"更新后在设置 → 关于 → 更新日志",
				],
				["Update panel, before downloading", "下载前在更新面板里"],
			],
			[
				["Highlights of a new version", "新版本的亮点"],
				["Plain bullets with the headings removed", "去掉小标题的一列圆点"],
				[
					"Update panel: headline, highlights, grouped list. After Restart to update: What's new once. Otherwise the title bar pill",
					"更新面板：一句话概括、亮点、分组列表。点了“重启以更新”后：显示一次“新内容”。其他情况：标题栏标签",
				],
			],
			[
				["Skip a version", "跳过某个版本"],
				["Not now, forgotten on the next launch", "“以后再说”，下次启动就忘了"],
				["Update panel · Skip this version", "更新面板 · 跳过此版本"],
			],
			[
				["Check for updates", "检查更新"],
				["Settings → About → Version", "设置 → 关于 → 版本"],
				[
					"Same place; the result opens the update panel",
					"同一位置，结果打开更新面板",
				],
			],
			[
				["Download progress", "下载进度"],
				[
					"Settings → About → Version, and the settings sidebar",
					"设置 → 关于 → 版本，设置侧栏",
				],
				[
					"Pill, tray row, update panel, Settings → About",
					"标签、托盘行、更新面板、设置 → 关于",
				],
			],
			[
				["Restart to update", "重启以更新"],
				["Settings → About, a dialog when ready", "设置 → 关于，就绪时弹框"],
				[
					"Pill, tray row, update panel, Settings → About",
					"标签、托盘行、更新面板、设置 → 关于",
				],
			],
			[
				["Download policy", "下载方式"],
				["Settings → About → Update downloads", "设置 → 关于 → 更新下载"],
				["Same place, clearer descriptions", "同一位置，说明更清楚"],
			],
			[
				["Update channel", "更新通道"],
				["Settings → About → Update channel", "设置 → 关于 → 更新通道"],
				["Unchanged", "不变"],
			],
			[
				["Update failed", "更新失败"],
				["An alert dialog", "警告对话框"],
				[
					"Pill and tray say so; the panel offers Try again and Download from GitHub",
					"标签和托盘显示失败，面板里可以再试一次或从 GitHub 下载",
				],
			],
		],
	);
	text("t-ref", "References", "参考");
	text("l-ref", "Where each choice comes from.", "每个选择的出处。");
	table(
		"ref-table",
		[
			["Choice", "选择"],
			["From", "出处"],
		],
		[
			[
				[
					"No modal for background apps; reminders in the app's own UI and the tray",
					"后台应用不弹模态框，提示放在应用自己的界面和托盘里",
				],
				[
					'Sparkle, <a class="link" href="https://sparkle-project.org/documentation/gentle-reminders/">Gentle update reminders</a>: scheduled alerts of background apps show behind other windows, so it adds a title bar button and a badge',
					'Sparkle <a class="link" href="https://sparkle-project.org/documentation/gentle-reminders/">Gentle update reminders</a>：后台应用的定时提示会落在其他窗口后面，所以加标题栏按钮和角标',
				],
			],
			[
				[
					"Skip this version, Remind me later, Install, with release notes",
					"跳过此版本、稍后提醒、安装，并附更新说明",
				],
				[
					"Sparkle's standard update alert; WinSparkle on Windows",
					"Sparkle 的标准更新弹窗；Windows 上的 WinSparkle",
				],
			],
			[
				[
					"A small Update available pill instead of a dialog",
					"用“有可用更新”小标签代替对话框",
				],
				[
					'Rogue Amoeba, <a class="link" href="https://weblog.rogueamoeba.com/2026/04/28/unobtrusive-update-notifications/">Unobtrusive update notifications</a> (28 April 2026)',
					'Rogue Amoeba <a class="link" href="https://weblog.rogueamoeba.com/2026/04/28/unobtrusive-update-notifications/">Unobtrusive update notifications</a>（2026-04-28）',
				],
			],
			[
				["Policies and Restart to update", "下载方式和“重启以更新”"],
				[
					'VS Code <a class="link" href="https://code.visualstudio.com/docs/enterprise/updates">update.mode</a> and the badge on its settings gear; Zed\'s title bar update button',
					'VS Code 的 <a class="link" href="https://code.visualstudio.com/docs/enterprise/updates">update.mode</a> 和设置齿轮上的角标；Zed 标题栏的更新按钮',
				],
			],
			[
				[
					"What's new once after an update, remembered per version",
					"更新后显示一次“新内容”，按版本记住",
				],
				[
					'VS Code <a class="link" href="https://github.com/microsoft/vscode/blob/main/src/vs/platform/update/common/update.config.contribution.ts">update.showReleaseNotes</a> (fetched online, which we avoid); OBS <a class="link" href="https://github.com/obsproject/obs-studio/blob/master/frontend/widgets/OBSBasic_Updater.cpp">What\'s New dialog</a>, keyed by InfoLastVersion (a web page, which we avoid); <a class="link" href="https://github.com/SvenTiigi/WhatsNewKit">WhatsNewKit</a> version store',
					'VS Code 的 <a class="link" href="https://github.com/microsoft/vscode/blob/main/src/vs/platform/update/common/update.config.contribution.ts">update.showReleaseNotes</a>（在线获取，我们不这样做）；OBS 的 <a class="link" href="https://github.com/obsproject/obs-studio/blob/master/frontend/widgets/OBSBasic_Updater.cpp">What\'s New 对话框</a>，按 InfoLastVersion 记住（网页，我们不这样做）；<a class="link" href="https://github.com/SvenTiigi/WhatsNewKit">WhatsNewKit</a> 的版本记录',
				],
			],
			[
				[
					"Illustration, heading, a few bullets, a primary and a secondary action; art tinted by the theme",
					"插画、标题、几条要点、一个主操作和一个次操作；插画按主题着色",
				],
				[
					'Zed, built on GPUI: <a class="link" href="https://github.com/zed-industries/zed/blob/main/crates/ui/src/components/notification/announcement_toast.rs">AnnouncementToast</a> and its <a class="link" href="https://github.com/zed-industries/zed/blob/main/crates/ui/src/components/ai/delta_illustration.rs">layered SVG illustration</a>; after an update it says Updated to Zed x and offers View Release Notes (<a class="link" href="https://github.com/zed-industries/zed/blob/main/crates/auto_update_ui/src/auto_update_ui.rs">auto_update_ui</a>). Zed is GPL, so we take the pattern, not the code',
					'Zed（同样基于 GPUI）：<a class="link" href="https://github.com/zed-industries/zed/blob/main/crates/ui/src/components/notification/announcement_toast.rs">AnnouncementToast</a> 和它的<a class="link" href="https://github.com/zed-industries/zed/blob/main/crates/ui/src/components/ai/delta_illustration.rs">分层 SVG 插画</a>；更新后提示 Updated to Zed x 并给出 View Release Notes（<a class="link" href="https://github.com/zed-industries/zed/blob/main/crates/auto_update_ui/src/auto_update_ui.rs">auto_update_ui</a>）。Zed 是 GPL，只借鉴做法，不拿代码',
				],
			],
			[
				[
					"A short muted loop per highlight, highlights before the full list",
					"每个亮点一段静音短循环，亮点放在完整列表前面",
				],
				[
					'VS Code release notes: a Release highlights list on <a class="link" href="https://code.visualstudio.com/updates">each release</a>, and features shown as <code>&lt;video autoplay loop muted&gt;</code> (<a class="link" href="https://github.com/microsoft/vscode-docs/blob/main/release-notes/v1_99.md">v1_99.md</a>). <a class="link" href="https://screen.studio/changelog">Screen Studio</a>: a few headed features, then Also new and fixes. <a class="link" href="https://www.raycast.com/changelog">Raycast</a>: a hero image, then New, Improvements, Fixes. <a class="link" href="https://linear.app/changelog">Linear</a>: one feature story, then fixes by area',
					'VS Code 更新说明：<a class="link" href="https://code.visualstudio.com/updates">每一版</a>开头有 Release highlights 列表，功能用 <code>&lt;video autoplay loop muted&gt;</code> 展示（<a class="link" href="https://github.com/microsoft/vscode-docs/blob/main/release-notes/v1_99.md">v1_99.md</a>）。<a class="link" href="https://screen.studio/changelog">Screen Studio</a>：几个带标题的功能，然后是 Also new 和修复。<a class="link" href="https://www.raycast.com/changelog">Raycast</a>：一张主图，然后是新增、改进、修复。<a class="link" href="https://linear.app/changelog">Linear</a>：一个功能故事，然后按模块列修复',
				],
			],
			[
				[
					"Short, optional, not shown again once dismissed, easy to find later; bundle media rather than make people wait for downloads",
					"简短、可跳过、关掉后不再出现、之后容易找到；媒体随应用打包，不让人等下载",
				],
				[
					'Apple HIG, <a class="link" href="https://developer.apple.com/design/human-interface-guidelines/onboarding">Onboarding</a>',
					'Apple HIG <a class="link" href="https://developer.apple.com/design/human-interface-guidelines/onboarding">Onboarding</a>',
				],
			],
			[
				[
					"Tips at the control only for single features, used sparingly",
					"控件旁的提示只用于单个功能，而且少用",
				],
				[
					'Fluent <a class="link" href="https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/teaching-tip">Teaching tip</a> (people read 3 to 5 words); Material <a class="link" href="https://m1.material.io/growth-communications/feature-discovery.html">Feature discovery</a> (one prompt per session, not on app open)',
					'Fluent <a class="link" href="https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/teaching-tip">Teaching tip</a>（人们只读 3 到 5 个词）；Material <a class="link" href="https://m1.material.io/growth-communications/feature-discovery.html">Feature discovery</a>（每次使用最多一次，不在启动时弹）',
				],
			],
			[
				[
					"Open-source editors in our field have no in-app What's new",
					"同类开源剪辑软件没有应用内的“新内容”",
				],
				[
					'Kdenlive keeps a <a class="link" href="https://docs.kdenlive.org/more_information/whats_new.html">What\'s New</a> page in its manual; Shotcut lists <a class="link" href="https://www.shotcutapp.com/download/releasenotes/">release notes</a> on its site',
					'Kdenlive 在手册里有 <a class="link" href="https://docs.kdenlive.org/more_information/whats_new.html">What\'s New</a> 页面；Shotcut 在网站上列<a class="link" href="https://www.shotcutapp.com/download/releasenotes/">更新说明</a>',
				],
			],
		],
	);
};

const wn = {
	tab: 0,
	pinned: false,
	hover: false,
	focus: false,
	motion: "on",
	once: false,
	progress: 0,
	allPanel: false,
	allWindow: false,
};

const LOOPS = [6000, 5000, 5000, 6000, 6000];
const HEADLINE = [
	"Compare two clips on one timeline, start from a blank project, and let your agent drive FrameEver from the command line.",
	"对比轨能在主轨下方同时播放第二个片段，空白项目和风格让剪辑不必从录制开始，按键显示成三维键帽并带声音，光标和自动缩放更顺，AI agent 能直接用帧刻的命令行；录制更稳，卡住的停止和丢失的显卡会说清楚。"
];

const HIGHLIGHTS = [
	{
		"icon": "columns-2",
		"en": [
			"Comparison track",
			"Play a second clip under the main track, side by side, stacked, picture in picture or wiped, each half framed on its own"
		],
		"zh": [
			"对比轨",
			"主轨下方再放一个片段，左右、上下、画中画或擦除对比，每一半可以单独取景"
		]
	},
	{
		"icon": "square-dashed",
		"en": [
			"Blank projects",
			"Start without a recording; the 8 Looks at the top of the presets menu preview on hover and apply in one click"
		],
		"zh": [
			"空白项目",
			"不用先录制就能新建，预设菜单顶部的 8 个风格悬停试看、一次应用"
		]
	},
	{
		"icon": "keyboard",
		"en": [
			"Keycaps and sounds",
			"Keys show as 3D keycaps, and key presses and clicks come with six bundled sound sets"
		],
		"zh": [
			"键帽与音效",
			"按键显示成三维键帽，按键和点击带六套随附的音色"
		]
	},
	{
		"icon": "mouse-pointer-2",
		"en": [
			"Cursor and zoom",
			"The cursor trails on a spring and lands on every click; auto zoom keeps clear of the camera and follows where the cursor rests"
		],
		"zh": [
			"光标与缩放",
			"光标带着弹簧拖尾落在每次点击上，自动缩放避开摄像头、跟着光标停留的地方走"
		]
	},
	{
		"icon": "workflow",
		"en": [
			"AI agents",
			"One click in the installer or Settings adds the frameever skill, so Claude Code, Codex and Cursor can record and export from the command line"
		],
		"zh": [
			"AI agent",
			"安装器和设置里一键装上 frameever skill，Claude Code、Codex、Cursor 直接用命令行录制和导出"
		]
	}
];

const CHANGES = [
	[
		[
			"New",
			"新增"
		],
		[
			"对比轨：在主轨下方同时播放第二个片段，来自录制或 MP4 文件，可拖动、修剪、删除、撤销；导出与预览一致",
			"对比布局：左右、上下、画中画、擦除、仅主轨、仅对比，带可拖动的分隔线，布局段之间平滑过渡",
			"对比轨每一半可独立取景（填充、适应、缩放、平移），对比片段可单独静音和调音量并与主轨混音",
			"新建空白项目：资源库的新建菜单和文件菜单都能创建，未添加内容时显示起始页，第一个片段替换空白画布",
			"编辑器预设菜单顶部新增 8 个“风格”：悬停时在预览上试看，点击一次应用背景、边距、圆角、阴影、窗口框、光标和缩放，可撤销",
			"三维键帽：经典、macOS、Windows、机械四种样式和浅色、深色、复古三种主题，按下回弹，打字文字逐个出现",
			"编辑器按键页新增显示打字和打字按键（按词、按键、整句），光标页新增点击声音",
			"按键和点击声音：六套随附的 CC0 音色（机械、低沉、笔记本、打字机、鼠标、触控板），预览、导出一致，选音色会试听",
			"新增“柔和”字幕样式并作为新字幕的默认；选中字幕时检查器头部有“字幕样式”按钮；字幕在预览上可以悬停、点选、拖动和缩放",
			"动态背景新增抖动样式，新背景默认抖动",
			"安装器新增“让 AI agent 使用帧刻”选项；设置 › 高级 › 命令行新增“AI agent”行，Claude Code、Codex、Cursor 各一行，可安装和移除",
			"frameever skill 按真实的命令行重写；`frameever agents remove` 移除已装的 skill；删除 MCP 服务器",
			"资源库首次打开有四个示例智能文件夹，智能文件夹规则加“大小”",
			"macOS 上 `frameever record --video-encoder hardware` 在默认会换成软件编码的尺寸和帧率下改用硬件编码器",
			"录制中显卡驱动停止或重启时，停止后提示画面从哪一刻起不再变化；命令行也会报告停在第几秒",
			"录制时持有跨进程录制锁，另一个 FrameEver 进程不再恢复、补完或收尾仍在录制的项目"
		]
	],
	[
		[
			"Improved",
			"改进"
		],
		[
			"新项目的光标：默认值换成跟随、点击动画和路径模糊，跟随用拖尾弹簧，每次按下、松开、拖动都落在点击的位置和时刻；旧项目保留原来的光标设置",
			"新项目的自动缩放跟着光标停留的地方走，并把焦点放进摄像头气泡留出的最大空区；手动缩放的取景不变",
			"屏幕、摄像头和光标的模糊沿每个像素这一帧走过的整条路径取样，缩放模糊以缩放原点为中心",
			"隐私遮罩的效果按框的大小计算，新增纯色样式，新建的遮罩默认纯色",
			"轨道都放得下时，鼠标滚轮沿时间平移；时间轴重绘更轻，轨道和片段的标签更清楚",
			"导出先用不含图层滤镜的精简合成管线，用到滤镜的帧再换完整管线；macOS 导出少两次平面复制",
			"Windows 录制按离每个帧时刻最近的画面取帧，60 Hz 上录 30 帧不再交替 16/50 毫秒；单屏录制的更新间隔跟随屏幕刷新率",
			"资源库“已压缩”改为图标，悬停显示节省比例，和“已导出”一样",
			"稳定版运行中也每小时检查一次更新，常驻托盘不再收不到新版提示；预览版从 2 小时改为 1 小时",
			"清掉了云端功能留下的代码和名字；旧版本写下的项目、规则和报告照常读取"
		]
	],
	[
		[
			"Fixed",
			"修复"
		],
		[
			"标题连续缩放时字形图集被填满后丢字",
			"硬件解码在第一帧前失败时整段改用软件解码；导出中解码出错时从前一个关键帧重解，仍解不出就停下并说明录制可能损坏",
			"Windows 上 NVENC 录到一半失效换成 libx264 后，驱动卡在释放里拖住编码线程",
			"Windows 上停止晚于上限且轨道 5 秒没有进展时，应用提前交还，录制在资源库卡片后面继续保存；命令行不再等满 120 秒",
			"命令行 Studio 录制中途采集失败时恢复已录下的部分，报告 captureFailed 并以 4 退出",
			"字幕和按键层、软件渲染（WARP）下新字形和小图标的写入不再等所有排队的帧画完",
			"macOS 上选择录制目标的覆盖层被全屏应用的窗口盖住",
			"空白项目在资源库里的时长按画布算，保留时间戳重写的预览图也会重新读取",
			"屏幕平移已经拖影时，静止的光标被拖影两次"
		]
	]
];


const changeCount = CHANGES.reduce((sum, [, items]) => sum + items.length, 0);
const code = (text) =>
	text
		.replaceAll("&", "&amp;")
		.replaceAll("<", "&lt;")
		.replace(/`([^`]+)`/g, "<code>$1</code>");

const allChanges = () =>
	`<div class="wn-all">${CHANGES.map(([[en, zh], items]) => `<div><h4>${L(en, zh)}<small class="tnum">${items.length}</small></h4><ul>${items.map((item) => `<li>${code(item)}</li>`).join("")}</ul></div>`).join("")}</div>`;

const moreButton = (open) =>
	`<button class="wn-more ${open ? "open" : ""}" data-wn-all aria-expanded="${open}">${L("All changes", "全部改动")}<span class="tnum">· ${changeCount}</span>${icon("chevron-down", "sm")}</button>`;

const tabButtons = () =>
	HIGHLIGHTS.map(
		(h, i) =>
			`<button class="wn-tab" role="tab" data-wn-tab="${i}" id="wn-tab-${i}" aria-controls="wn-pane">${L(h.en[0], h.zh[0])}</button>`,
	).join("") +
	`<button class="wn-tab wn-all-tab" role="tab" data-wn-changes id="wn-tab-all" aria-controls="wn-changes">${L("All changes", "全部改动")}<small class="tnum">${changeCount}</small></button>`;

const mediaUrl = (index) => `whats-new-media.html#scene=${index + 1}&live=1`;

const windowShell = () =>
	`<div class="wn-window" role="dialog" aria-label="${pick("What's new", "新内容")}"><aside class="wn-side"><div class="wn-head"><b class="wn-title">${L("What's new", "新内容")}</b><span class="badge klein tnum">${NEW}</span></div><div class="wn-tabs" role="tablist" aria-orientation="vertical" aria-label="${pick("Highlights", "亮点")}">${tabButtons()}</div></aside><div class="wn-main" data-wn-car><div class="wn-bar"><button class="btn ghost icon" aria-label="${pick("Close", "关闭")}">${icon("x", "sm")}</button></div><div class="wn-body"><div class="wn-view" data-wn-picture><div class="wn-stage" id="wn-pane" role="tabpanel" data-wn-stage><div class="wn-strip" data-wn-strip>${HIGHLIGHTS.map((_, i) => `<div class="wn-pane"><iframe title="" src="${mediaUrl(i)}" loading="eager" tabindex="-1"></iframe></div>`).join("")}</div><button class="wn-play" data-wn-play aria-label="${pick("Play", "播放")}">${icon("play")}</button></div><p class="wn-line" id="wn-line" aria-live="off"></p></div><div class="wn-view wn-changes" id="wn-changes" role="tabpanel" data-wn-changes-view hidden>${allChanges()}</div></div><div class="wn-foot"><span class="grow"></span><button class="btn primary">${L("Continue", "继续")}</button></div></div></div>`;

const panelBeforeInstall = () =>
	`<div class="up-panel" role="dialog"><header><b>FrameEver ${NEW}</b><small class="tnum">${L(`You have ${NOW} · Stable · 28 Nov 2026`, `当前 ${NOW} · 正式版 · 2026-11-28`)}</small><button class="btn ghost icon" aria-label="${pick("Close", "关闭")}">${icon("x", "sm")}</button></header><p class="wn-sum">${L(...HEADLINE)}</p><div class="wn-mini">${HIGHLIGHTS.map((h) => `<div><span class="wn-tile">${icon(h.icon, "sm")}</span><span><b>${L(h.en[0], h.zh[0])}</b><small>${L(h.en[1], h.zh[1])}</small></span></div>`).join("")}</div>${wn.allPanel ? allChanges() : ""}<div class="up-acts">${moreButton(wn.allPanel)}<span class="grow"></span><a class="link">${L("Full changelog", "完整更新日志")}${icon("external-link", "sm")}</a></div><div class="up-acts"><button class="btn ghost">${L("Skip this version", "跳过此版本")}</button><span class="grow"></span><button class="btn">${L("Remind me later", "稍后提醒")}</button><button class="btn primary">${L("Download and install", "下载并安装")}</button></div></div>`;

const updatedPill = (opened) =>
	`<div class="bar-row"><span class="grow">FrameEver</span>${opened ? "" : `<button class="up-pill">${icon("wand-sparkles", "sm")}${L(`What's new in ${NEW}`, `${NEW} 新内容`)}</button>`}<button class="btn ghost icon" aria-label="${pick("Settings", "设置")}">${icon("settings", "sm")}</button></div><div class="up-body"></div>`;

const wnTool = (key, label, options) =>
	`<div class="tool"><span>${L(...label)}</span><div class="seg" data-wn-tool="${key}">${options.map(([v, en, zh]) => `<button class="${wn[key] === v ? "on" : ""}" data-v="${v}">${L(en, zh)}</button>`).join("")}</div></div>`;

const frames = () => [...document.querySelectorAll("[data-wn-strip] iframe")];
const ready = new Set();
const post = (index, message) => {
	frames()[index]?.contentWindow?.postMessage({ wn: true, ...message }, "*");
};

const paused = () => wn.hover || wn.allWindow || (wn.focus && !wn.pinned);
const playing = () => wn.motion === "on" && !paused();

const applyMedia = () => {
	frames().forEach((_, i) => {
		if (!ready.has(i)) return;
		if (i !== wn.tab) return post(i, { cmd: "still" });
		if (wn.motion === "off") return wn.once ? undefined : post(i, { cmd: "still" });
		post(i, { cmd: playing() ? "resume" : "pause" });
	});
};

const syncWindow = () => {
	const car = document.querySelector("[data-wn-car]");
	if (!car) return;
	document.querySelectorAll("[data-wn-tab]").forEach((el, i) => {
		const on = i === wn.tab && !wn.allWindow;
		el.classList.toggle("on", on);
		el.setAttribute("aria-selected", on);
		el.tabIndex = on ? 0 : -1;
		el.style.setProperty("--p", on && wn.motion === "on" ? wn.progress : on && wn.once ? wn.progress : 0);
	});
	const allTab = document.querySelector("[data-wn-changes]");
	allTab.classList.toggle("on", wn.allWindow);
	allTab.setAttribute("aria-selected", wn.allWindow);
	allTab.tabIndex = wn.allWindow ? 0 : -1;
	document.querySelector("[data-wn-picture]").hidden = wn.allWindow;
	document.querySelector("[data-wn-changes-view]").hidden = !wn.allWindow;
	const h = HIGHLIGHTS[wn.tab];
	document.getElementById("wn-line").innerHTML = L(h.en[1], h.zh[1]);
	const strip = document.querySelector("[data-wn-strip]");
	strip.classList.toggle("calm", wn.motion === "off");
	strip.style.transform = `translateX(${-wn.tab * 20}%)`;
	document.querySelector("[data-wn-play]").hidden = !(wn.motion === "off" && !wn.once);
};

const enter = (index, manual) => {
	wn.tab = index;
	wn.allWindow = false;
	wn.progress = 0;
	wn.once = false;
	if (manual) wn.pinned = true;
	syncWindow();
	frames().forEach((_, i) => {
		if (!ready.has(i)) return;
		if (i === index && wn.motion === "on") post(i, { cmd: "play", from: 0 });
		else post(i, { cmd: "still" });
	});
	if (wn.motion === "on" && ready.has(index) && paused()) post(index, { cmd: "pause" });
};

const advance = () => enter((wn.tab + 1) % HIGHLIGHTS.length, false);

window.addEventListener("message", (event) => {
	const data = event.data;
	if (!data?.wn) return;
	if (data.type === "ready") {
		ready.add(data.index);
		if (data.index === wn.tab) enter(wn.tab, false);
		else post(data.index, { cmd: "still" });
		return;
	}
	if (data.index !== wn.tab) return;
	if (data.type === "tick") {
		wn.progress = data.t / data.loop;
		document
			.querySelector(`[data-wn-tab="${wn.tab}"]`)
			?.style.setProperty("--p", wn.progress);
	} else if (data.type === "loop" && !wn.pinned && wn.motion === "on") {
		advance();
	} else if (data.type === "ended") {
		wn.once = false;
		wn.progress = 0;
		syncWindow();
	}
});

const mountWindow = () => {
	const host = document.getElementById("wn-window-host");
	if (!host || host.firstChild) return;
	host.innerHTML = windowShell();
	const stage = host.querySelector("[data-wn-stage]");
	const car = host.querySelector(".wn-window");
	stage.addEventListener("pointerenter", () => {
		wn.hover = true;
		applyMedia();
	});
	stage.addEventListener("pointerleave", () => {
		wn.hover = false;
		applyMedia();
	});
	car.addEventListener("focusin", (event) => {
		if (!event.target.matches(":focus-visible")) return;
		wn.focus = true;
		applyMedia();
	});
	car.addEventListener("focusout", () => {
		wn.focus = false;
		applyMedia();
	});
	car.addEventListener("keydown", (event) => {
		const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
		if (!step || !event.target.closest("[role=tablist]")) return;
		event.preventDefault();
		const from = wn.allWindow ? (step > 0 ? -1 : HIGHLIGHTS.length) : wn.tab;
		const next = (from + step + HIGHLIGHTS.length) % HIGHLIGHTS.length;
		enter(next, true);
		document.querySelector(`[data-wn-tab="${next}"]`).focus();
		applyMedia();
	});
	syncWindow();
};

const caption = (en, zh) => `<figcaption>${L(en, zh)}</figcaption>`;

const relabelWindow = () => {
	const dialog = document.querySelector(".wn-window");
	if (!dialog) return;
	dialog.setAttribute("aria-label", pick("What's new", "新内容"));
	dialog.querySelector(".btn.icon").setAttribute("aria-label", pick("Close", "关闭"));
	dialog.querySelector("[role=tablist]").setAttribute("aria-label", pick("Highlights", "亮点"));
	dialog.querySelector("[data-wn-play]").setAttribute("aria-label", pick("Play", "播放"));
};

const paintWhatsNew = () => {
	document.getElementById("wn-tools").innerHTML =
		wnTool(
			"motion",
			["Motion", "动效"],
			[
				["on", "Animated", "动画"],
				["off", "Reduced motion", "减少动画"],
			],
		) +
		`<div class="tool"><span>${L("Window", "窗口")}</span><button class="btn" data-wn-restart>${icon("refresh-cw", "sm")}${L("Open again", "重新打开")}</button></div>`;
	const grid = document.getElementById("wn-grid");
	if (!grid.firstChild)
		grid.innerHTML = [
			`<figure><div class="place wn-place" id="wn-window-host"></div>${caption(
				"After Restart to update: the update window opens once as What's new, a 16:9 window. The sidebar names each highlight (up to five); the selected row is filled and a thin blue bar in it fills while its animation plays, then the picture slides to the next row. All changes · N at the bottom of the sidebar shows the grouped list in the right pane, so the window never changes size. Hovering the picture pauses it; clicking a row or pressing ↑ ↓ switches and stops the auto-advance for good. The five pictures are the clips that pnpm fe whats-new renders from whats-new-media.html, played live here",
				"点了“重启以更新”之后：更新窗口以“新内容”打开一次，16:9 的窗口。左侧栏列出每个亮点（最多五个）；选中的一行有底色，行内一条细蓝条随动画填满，播完一遍后画面横向滑到下一行。侧栏底部的“全部改动 · N”在右侧显示分组的改动列表，窗口大小不变。鼠标停在画面上会暂停；点某一行或按 ↑ ↓ 切换，并且从此不再自动切换。五个画面就是 pnpm fe whats-new 从 whats-new-media.html 渲染的短片，这里是实时播放",
			)}</figure>`,
			`<figure><div class="place" id="wn-panel-host"></div>${caption(
				"Before installing: the update panel stays text. The headline, the highlights as an icon, a bold title and one line each, and All changes with the 新增 / 改进 / 修复 headings kept, one click away. Nothing besides the manifest is downloaded before you choose to update",
				"安装前：更新面板只放文字。一句话概括、每个亮点一个图标加加粗标题和一行说明，“全部改动”保留新增 / 改进 / 修复的小标题，点一下展开。你决定更新之前，除了更新清单什么都不下载",
			)}</figure>`,
			`<figure><div class="place" id="wn-pill-host"></div>${caption(
				"Every launch after the first: nothing opens. The title bar pill says What's new in 1.2.0 until you open it, then it is gone (below)",
				"之后的每次启动：什么都不弹出。标题栏标签显示“1.2.0 新内容”，直到你打开它，之后消失（下方）",
			)}</figure>`,
		].join("");
	document.getElementById("wn-panel-host").innerHTML = panelBeforeInstall();
	document.getElementById("wn-pill-host").innerHTML = updatedPill(false) + updatedPill(true);
	mountWindow();
	relabelWindow();
	syncWindow();
	applyMedia();
};

const SOURCE = `## [1.2.0] — 未发布

对比轨能在主轨下方同时播放第二个片段，空白项目和风格让剪辑不必从录制开始，按键显示成三维键帽并带声音，光标和自动缩放更顺，AI agent 能直接用帧刻的命令行；录制更稳，卡住的停止和丢失的显卡会说清楚。

### 亮点
- **对比轨**：主轨下方再放一个片段，左右、上下、画中画或擦除对比，每一半可以单独取景
- **空白项目**：不用先录制就能新建，预设菜单顶部的 8 个风格悬停试看、一次应用
- **键帽与音效**：按键显示成三维键帽，按键和点击带六套随附的音色
- **光标与缩放**：光标带着弹簧拖尾落在每次点击上，自动缩放避开摄像头、跟着光标停留的地方走
- **AI agent**：安装器和设置里一键装上 frameever skill，Claude Code、Codex、Cursor 直接用命令行录制和导出

### Highlights
Compare two clips on one timeline, start from a blank project, and let your agent drive FrameEver from the command line.

- **Comparison track**: play a second clip under the main track, side by side, stacked, picture in picture or wiped, each half framed on its own
- **Blank projects**: start without a recording; the 8 Looks at the top of the presets menu preview on hover and apply in one click
- **Keycaps and sounds**: keys show as 3D keycaps, and key presses and clicks come with six bundled sound sets
- **Cursor and zoom**: the cursor trails on a spring and lands on every click; auto zoom keeps clear of the camera and follows where the cursor rests
- **AI agents**: one click in the installer or Settings adds the frameever skill, so Claude Code, Codex and Cursor can record and export from the command line

### 新增
- …

### 改进
- …

### 修复
- …`;

const measure = [
	[
		["Window", "窗口"],
		[
			"960 × 540 (16:9) logical px, radius-lg, popover background, 1 px border, clipped. Two columns: a 280 px sidebar and the rest. The size never changes, whichever row is selected",
			"逻辑尺寸 960 × 540（16:9），radius-lg，popover 背景，1 px 边框，内容裁切。两列：280 px 的侧栏和其余部分。无论选中哪一行，窗口大小都不变",
		],
	],
	[
		["Sidebar head", "侧栏顶部"],
		[
			"What's new in 16 / 22 weight 600 on the left, the version badge (klein, tabular figures) on the right. No sentence under it: the version is all that says which release this is",
			"左边“新内容”，16 / 22 字重 600，右边是版本徽标（克莱因蓝，等宽数字）。下面没有句子：版本号就是全部的版本信息",
		],
	],
	[
		["Highlight rows", "亮点行"],
		[
			"One row per highlight (up to five), 44 high, 12 side padding, radius-sm, 2 between rows, 13.5 / 20. Unselected: muted text, weight 400, secondary background on hover. Selected: selection background and foreground, weight 500, so the selected row is the visual centre of the sidebar",
			"每个亮点一行（最多五行），高 44，左右内边距 12，radius-sm，行距 2，13.5 / 20。未选中：弱化文字，字重 400，悬停时 secondary 背景。选中：selection 背景和前景色，字重 500，选中行就是侧栏的视觉中心",
		],
	],
	[
		["Progress", "进度"],
		[
			"Inside the selected row, 6 above its bottom edge and 12 in from each side: a 2 px track (border-strong) with a 2 px primary bar on it, as wide as the loop progress (0 to 100%). It is a second cue; the fill background is the first, so a bar that is 0 wide at the start still shows which row is selected",
			"在选中行内部，距下沿 6、左右各缩进 12：一条 2 px 的轨道（border-strong），上面是 2 px 的 primary 进度条，宽度是循环进度（0 到 100%）。它是第二个提示；底色才是第一个，所以进度刚开始为 0 时也能看出选中了哪一行",
		],
	],
	[
		["All changes", "全部改动"],
		[
			"The last row of the sidebar, pushed to the bottom, same row style, with the change count on the right in small tabular figures. Selected, it shows the grouped list in the right pane, 12 / 16 on secondary with the 新增 / 改进 / 修复 headings, one line per change, scrolling inside the pane. No progress bar, and the auto-advance stops",
			"侧栏最后一行，贴在底部，行样式相同，右边是小号等宽数字的改动数量。选中后右侧显示分组的改动列表，12 / 16，secondary 底色，保留新增 / 改进 / 修复小标题，每条改动一行，在右侧区域内滚动。没有进度条，自动切换停止",
		],
	],
	[
		["Close", "关闭"],
		[
			"A close icon button at the top right of the right column, in a 44 high strip above the picture. The whole window drags, except its controls",
			"右列右上角的关闭图标按钮，位于画面上方 44 高的一条空白里。整个窗口都能拖动，控件除外",
		],
	],
	[
		["Picture", "画面"],
		[
			"640 × 360 px (16:9), 20 in from the right column's edges, radius-md, clipped. The clip is 800 × 450 and is drawn to fit the width. Its frames come from the dark theme whatever the app theme is",
			"640 × 360 px（16:9），距右列边缘 20，radius-md，裁切。短片是 800 × 450，按宽度缩放绘制。无论应用主题如何，画面都是深色主题渲染的",
		],
	],
	[
		["Caption", "说明"],
		[
			"The highlight's sentence under the picture, 13.5 / 20, muted, 12 below it. By the copy rule it is one line; room for two lines is kept so the picture does not move between rows and an older, longer sentence is not cut",
			"画面下面是这个亮点的一句话，13.5 / 20，弱化色，距画面 12。按文案规则它只有一行；预留两行的高度，切换时画面不跳动，较早版本里更长的句子也不会被截断",
		],
	],
	[
		["Slide", "滑动"],
		[
			"The five pictures sit in one row; the row moves left by one picture width in 380 ms (--duration-move, --ease-move). Reduced motion: no slide, the picture changes at once",
			"五个画面排成一行，整行向左移动一个画面宽度，用时 380 ms（--duration-move、--ease-move）。减少动画时：不滑动，画面直接切换",
		],
	],
	[
		["Foot", "底栏"],
		[
			"Continue (primary) at the right of the right column, 12 above and 16 below. Nothing else lives there; All changes is in the sidebar",
			"“继续”（主按钮）在右列右侧，上 12 下 16。没有别的东西；“全部改动”在侧栏里",
		],
	],
];

const copyWhatsNew = () => {
	text("t-wn", "What's new", "新内容");
	text(
		"l-wn",
		"Decided by the owner (AniBullet/FrameEver#292): the update panel stays text; after you press Restart to update the same window opens once as What's new, a 960 × 540 window with up to five highlights listed in a sidebar and a looping animation for each. Every later launch only lights the title bar pill. The media ships inside the new version: nothing is downloaded for it, nothing is tracked. The text is the 1.2.0 section of CHANGELOG.md.",
		"产品负责人已定（AniBullet/FrameEver#292）：更新面板只放文字；点了“重启以更新”之后，同一个窗口以“新内容”打开一次，960 × 540 的窗口，左侧栏最多列五个亮点，每个亮点一段循环动画。之后每次启动只点亮标题栏标签。媒体随新版本一起安装：不为它下载任何东西，不记录任何行为。文字就是 CHANGELOG.md 里 1.2.0 那一节。",
	);
	text("t-wn-measure", "Measurements", "尺寸");
	table(
		"wn-measure",
		[
			["Part", "部分"],
			["Spec", "规格"],
		],
		measure,
	);
	text("t-wn-options", "Options considered", "考虑过的方案");
	table(
		"wn-options",
		[
			["Option", "方案"],
			["Where and when", "位置和时机"],
			["Media", "媒体"],
			["Verdict", "结论"],
		],
		[
			[
				[
					"<b>B4. What's new once, as a sidebar list with a filled selection and a progress bar inside it</b>",
					"<b>B4. 更新重启后显示一次“新内容”，左侧栏列表、选中行有底色、进度条在行内</b>",
				],
				[
					"The update window, after your own Restart to update; the title bar pill otherwise. Reopened from Settings → About and the command palette",
					"更新窗口，在你自己点了“重启以更新”之后；否则只在标题栏标签上提示。可从设置 → 关于和命令面板再打开",
				],
				[
					"Up to five animated WebP clips rendered by pnpm fe whats-new from this site's own pages",
					"最多五段动画 WebP，由 pnpm fe whats-new 从本站自己的页面渲染",
				],
				[
					'<span class="badge klein">Chosen</span> Owner\'s call, 2026-12-09. The sidebar names every highlight, the filled row says where you are and the bar in it says how long is left, so count, names and position show without a second widget. A vertical list has room for five titles at any length, and All changes sits in the same list instead of growing the window. Nothing to download, works offline, same moment as VS Code, OBS and Zed',
					'<span class="badge klein">已选</span> 产品负责人 2026-12-09 决定。侧栏给每个亮点命名，有底色的一行说明现在在哪，行里的进度条说明还剩多久，数量、名称和位置不用再加别的控件就能看到。竖排的列表放得下五个任意长度的标题，“全部改动”也在同一个列表里，不再撑大窗口。不用下载，离线可用，时机和 VS Code、OBS、Zed 相同',
				],
			],
			[
				[
					"B3. Tabs across the top with a filling underline (shipped in 1.2.0)",
					"B3. 顶部标签加随动画填满的下划线（1.2.0 已上线）",
				],
				["Same window, 560 × 616", "同一个窗口，560 × 616"],
				["Same clips", "同样的短片"],
				[
					"Replaced by the owner (AniBullet/FrameEver#293): the selected tab was only slightly brighter text and its underline is 0 wide at the start, the headline and Updated to <version> pushed the picture down, only the thin top row dragged the window, and All changes grew it to 836 px",
					"被产品负责人替换（AniBullet/FrameEver#293）：选中的标签只是文字稍亮，下划线一开始宽度为 0，大标题和“已更新到 <版本>”把画面挤下去，只有顶上一条能拖动窗口，“全部改动”还会把窗口撑到 836 px",
				],
			],
			[
				[
					"B1. Picture plus a 1–3 row list that drives it (first proposal)",
					"B1. 一张画面加 1–3 行列表来驱动它（最初方案）",
				],
				["Same window", "同一个窗口"],
				["Clips and flat art", "短片和扁平插画"],
				[
					"Replaced by the owner: the list repeated what the picture shows, only three rows fit, and the progress line sat in the list instead of the picture",
					"被产品负责人替换：列表重复了画面里的内容，只放得下三行，进度线在列表里而不在画面上",
				],
			],
			[
				[
					"B2. Hero carousel with a segmented progress bar and titles over the picture (up to three)",
					"B2. 带分段进度条、标题压在画面上的横幅轮播（最多三个）",
				],
				["Same window", "同一个窗口"],
				["One animated page per highlight", "每个亮点一页动画"],
				[
					"Replaced by the owner within the day: segments count the pages but do not name them, and text over the picture needs a scrim for contrast. Tabs keep the picture clean and the names readable",
					"当天被产品负责人替换：分段条只数页数不命名，压在画面上的文字要加遮罩才有对比度。标签让画面干净、名字清楚",
				],
			],
			[
				[
					"A. Media cards in the update panel, before installing",
					"A. 安装前在更新面板里放媒体卡片",
				],
				["Update panel, while deciding", "更新面板，决定要不要更新时"],
				[
					"Clips downloaded as Release assets next to latest.json",
					"作为 Release 附件和 latest.json 一起下载的短片",
				],
				[
					"Not as the main place: it downloads media before you chose to update, the 440 px panel is small, the old version can't open the new feature, and a failed download leaves empty cards. Its text part stays in the panel",
					"不作为主要位置：你还没决定更新就要下载媒体，440 px 的面板太小，旧版本打不开新功能，下载失败会留下空卡片。文字部分保留在面板里",
				],
			],
			[
				["C. Tips next to each new control", "C. 在每个新控件旁边放提示"],
				[
					"At the control, the first time it is seen",
					"在控件旁边，第一次看到时",
				],
				["None", "无"],
				[
					"Not as the main vehicle: many changes have no single control (export, fixes, several displays), and tips spread over sessions never say what changed as a whole. Apple, Fluent and Material advise using them sparingly. It is not used",
					"不作为主要方式：很多改动没有一个对应的控件（导出、修复、多显示器），分散在多次使用里的提示说不清这一版整体改了什么。Apple、Fluent 和 Material 都建议少用。这一版不用",
				],
			],
			[
				["D. A hosted page in a web view", "D. 用网页视图显示托管页面"],
				["A window loading our website", "加载网站的窗口"],
				["Anything the page holds", "网页里的任何东西"],
				[
					"Ruled out: GPUI has no web view, ADR-0002 allows only update checks and downloads from our Releases, and a hosted page can change after release and count views",
					"排除：GPUI 没有网页视图，ADR-0002 只允许从我们的 Releases 检查和下载更新，托管页面发布后还能改，还能统计访问",
				],
			],
			[
				["E. Paged sheet with Next and dots", "E. 分页卡片，带“下一页”和圆点"],
				["A modal after launch", "启动后的模态窗口"],
				["One picture per page", "每页一张图"],
				[
					"Rejected: it reads as a slideshow and hides four of five highlights behind clicks. Tabs show all five names at once",
					"放弃：看起来像幻灯片，五个亮点里有四个要点几下才看得到。标签让五个名字同时可见",
				],
			],
		],
	);
	text(
		"t-wn-source",
		"CHANGELOG.md stays the one source",
		"CHANGELOG.md 仍是唯一来源",
	);
	text(
		"l-wn-source",
		"Each version gains a ### 亮点 block and its English twin ### Highlights: up to five lines, each a bold title (at most 6 Chinese characters or 2–3 English words), a colon and one sentence (at most 24 Chinese characters or about 12 English words, which is the caption's one line). The English block starts with one headline sentence, then a blank line; the Chinese summary line above the blocks is its headline. Only the update panel shows the headline; the What's new window does not. Both read well on the GitHub Release page as they are. The app picks the block in the UI language and falls back to 亮点; media is matched by position (assets/whats-new/<version>/1.webp to 5.webp). A version without the block (a patch release) shows no What's new, only the pill's plain update states. The rest of the section is unchanged and is shown under its headings instead of flattened. Below is the real 1.2.0 section.",
		"每个版本多一个 ### 亮点 块和对应的英文 ### Highlights：最多五行，每行是加粗标题（不超过 6 个汉字或 2–3 个英文单词）、冒号和一句话（不超过 24 个汉字或约 12 个英文单词，也就是说明的那一行）。英文块先写一句英文概括再空一行；块上面那句中文概括就是中文的大标题。大标题只在更新面板里显示，“新内容”窗口不显示。两块在 GitHub Release 页面上原样就好读。应用按界面语言选块，没有时用“亮点”；媒体按顺序对应（assets/whats-new/<版本>/1.webp 到 5.webp）。没有这个块的版本（补丁版）不显示“新内容”，只有标题栏标签的普通更新状态。其余内容不变，按原小标题分组显示，不再压成一列。下面是 1.2.0 这一节的真实内容。",
	);
	document.getElementById("wn-source").textContent = SOURCE;
	text("t-wn-media", "How a release gets its media", "发版时媒体从哪里来");
	table(
		"wn-media",
		[
			["Kind", "类型"],
			["Use it when", "什么时候用"],
			["How it is made", "怎么做"],
			["Budget", "预算"],
		],
		[
			[
				["Clip", "短片"],
				[
					"Every highlight. The scene is built on a design page, so it looks like the real interface",
					"每个亮点都用。场景在设计页上用 HTML 搭出来，看上去和真实界面一样",
				],
				[
					"Each highlight is a scripted scene in docs/design/surfaces/whats-new-scenes.js. pnpm fe whats-new <version> opens whats-new-media.html in a headless Edge or Chrome, steps each scene frame by frame and writes animated WebP files to apps/desktop-gpui/assets/whats-new/<version>/<n>.webp, matched to the highlights by position. Run it again after any change to a scene. Only our own design pages are drawn: never a screen, never the running app",
					"每个亮点是 docs/design/surfaces/whats-new-scenes.js 里的一个脚本化场景。pnpm fe whats-new <版本> 在无界面的 Edge 或 Chrome 里打开 whats-new-media.html，逐帧推进每个场景，写出动画 WebP 到 apps/desktop-gpui/assets/whats-new/<版本>/<n>.webp，按顺序对应亮点。场景改了就重跑一次。只渲染我们自己的设计页：不录屏幕，不录运行中的应用",
				],
				[
					"Animated WebP, 800 × 450, 20 fps, a loop of 4 to 6 s that ends where it starts, at most 600 KB per clip. The scene shows icons, shapes, numbers, key glyphs and proper nouns only, so one clip serves both languages",
					"动画 WebP，800 × 450，20 fps，4 到 6 秒的循环，结尾接得上开头，每段最多 600 KB。场景里只有图标、形状、数字、键帽符号和专有名词，一段短片同时服务两种语言",
				],
			],
			[
				["Export clip", "导出短片"],
				[
					"The change shows only in an exported video: captions, backgrounds, motion blur",
					"改动只在导出的视频里看得到：字幕、背景、运动模糊",
				],
				[
					"Build a synthetic project from the fixtures in crates/verify, render it with frameever export, then convert to the same WebP. No screen is recorded and no one's recording is opened",
					"用 crates/verify 里的 fixture 生成合成项目，用 frameever export 渲染，再转成同样的 WebP。不录任何屏幕，不打开任何人的录制",
				],
				["Same as a clip", "同短片"],
			],
			[
				["Still", "静帧"],
				[
					"Reduced motion is on (Windows animation effects off, macOS Reduce motion)",
					"开了减少动画（Windows 关闭动画效果，macOS 减少动态效果）",
				],
				[
					"The first frame of the clip, which every scene is built to make a good picture. A Play button over it plays the clip once",
					"短片的第一帧，每个场景都按“第一帧本身就是一张好图”来搭。点上面的播放按钮放一遍",
				],
				["Nothing extra to ship", "不用另外打包"],
			],
			[
				["Release", "整版"],
				[
					"Only the newest version's media ship; older versions show text in Settings → About → Changelog",
					"只打包最新版本的媒体；旧版本在设置 → 关于 → 更新日志里只显示文字",
				],
				[
					"pnpm fe whats-new deletes every other version's folder. The release check refuses a release whose highlight has no clip or whose clip is over budget",
					"pnpm fe whats-new 会删掉其他版本的文件夹。发版检查会拒绝亮点没有短片或短片超预算的版本",
				],
				[
					"At most five highlights, at most 3 MB per release in total (the assets folder is about 67 MB today)",
					"最多五个亮点，每版合计最多 3 MB（现在 assets 文件夹约 67 MB）",
				],
			],
		],
	);
	text("t-wn-rules", "Behaviour", "行为");
	table(
		"wn-rules",
		[
			["Case", "情况"],
			["What happens", "结果"],
		],
		[
			[
				["You pressed Restart to update", "你点了“重启以更新”"],
				[
					"After the restart the update window opens once as What's new on the first row. Continue, Esc or the close button ends it; the version is saved as seen, on this machine only",
					"重启后更新窗口以“新内容”打开一次，停在第一行。点“继续”、按 Esc 或关闭按钮结束；这个版本记为已看过，只存在本机",
				],
			],
			[
				[
					"FrameEver started in the tray, or you ran the installer yourself",
					"FrameEver 开机启动到托盘，或者你自己运行了安装包",
				],
				[
					"Nothing opens. The title bar pill says What's new in <version> and the tray's first row says What's new until you open it or the next version arrives",
					"什么都不打开。标题栏标签显示“<版本> 新内容”，托盘第一行显示“新内容”，直到你打开它或下一个版本到来",
				],
			],
			[
				["Playing", "播放中"],
				[
					"The selected row's animation loops once, the bar inside the row fills, then the picture slides to the next row. After the fifth it goes back to the first",
					"选中行的动画播一遍，行里的进度条随之填满，然后画面滑到下一行。第五个之后回到第一个",
				],
			],
			[
				["Pointer over the picture", "鼠标停在画面上"],
				[
					"The animation and the bar pause; moving away resumes. Over the sidebar or the caption nothing pauses, so clicking a row never freezes it",
					"动画和进度条暂停，移开后继续。鼠标在侧栏或说明文字上不暂停，所以点某一行不会让画面冻住",
				],
			],
			[
				["Keyboard focus", "键盘焦点"],
				[
					"Tab reaches the sidebar and pauses everything while focus is there. ↑ ↓ (and ← →) switch rows, wrap around, and move focus with them. After the first manual switch the animation plays again",
					"Tab 键走到侧栏，焦点在那里时一切暂停。↑ ↓（以及 ← →）切换行，首尾相接，焦点跟着移动。第一次手动切换之后动画恢复播放",
				],
			],
			[
				["You click a row or press ↑ ↓", "你点了某一行或按了 ↑ ↓"],
				[
					"The picture slides to it and plays from the start. It keeps looping on that row and never advances by itself again in this window",
					"画面滑到它并从头播放。它在这一行上一直循环，这个窗口里不再自动切换",
				],
			],
			[
				["Reduced motion", "减少动画"],
				[
					"No slide, no autoplay. Each row shows its first frame with a Play button; Play plays the clip once and returns to the first frame. Rows switch at once, and the bar in the selected row stays empty",
					"不滑动，不自动播放。每一行显示短片第一帧和一个播放按钮；点播放放一遍，然后回到第一帧。行直接切换，选中行里的进度条保持为空",
				],
			],
			[
				["You skipped versions (1.1.4 to 1.2.0)", "跨了几个版本（1.1.4 到 1.2.0）"],
				[
					"The rows are the newest version's highlights. All changes lists that version's changes; older versions are in Settings › Changelog",
					"行是最新版本的亮点。“全部改动”列出这一版的改动；更早的版本在设置 › 更新日志里",
				],
			],
			[
				["A recording starts while it is open", "打开时开始录制"],
				["The window closes and counts as seen", "窗口关闭，算作已看过"],
			],
			[
				["Opening it again", "再次打开"],
				[
					"Settings → About → Changelog shows the version list with the newest version's highlights as stills that open this window, and the command palette has What's new",
					"设置 → 关于 → 更新日志显示版本列表，最新版本的亮点是能打开这个窗口的静帧，命令面板里有“新内容”",
				],
			],
			[
				["A version without a highlights block", "没有亮点块的版本"],
				[
					"No What's new window and no pill; the update panel shows the headline and All changes only",
					"没有“新内容”窗口，也没有标签；更新面板只显示概括句和“全部改动”",
				],
			],
			[
				["First install", "首次安装"],
				["No What's new; onboarding covers it", "不显示“新内容”，由引导负责"],
			],
		],
	);
	text("t-wn-decide", "Decided", "已决定");
	table(
		"wn-decide",
		[
			["Question", "问题"],
			["Decision (owner, 2026-12-09)", "决定（产品负责人，2026-12-09）"],
		],
		[
			[
				[
					"English highlights. The changelog is Chinese only, so the English UI shows Chinese notes today",
					"英文亮点。更新日志只有中文，所以现在英文界面显示的也是中文说明",
				],
				[
					"Write ### Highlights beside ### 亮点 (up to five lines per release, with a headline sentence); the rest stays Chinese, so in the English window All changes lists Chinese lines",
					"在 ### 亮点 旁边写 ### Highlights（每版最多五行，外加一句概括）；其余仍只写中文，所以英文窗口里“全部改动”显示的是中文",
				],
			],
			[
				[
					"Open What's new by itself after Restart to update",
					"点了“重启以更新”后自动打开“新内容”",
				],
				[
					"Yes, once, because it continues the restart you asked for; every other launch only lights the pill",
					"打开，只一次，因为它接着你自己要的重启；其他启动只点亮标签",
				],
			],
			[
				["Media budget and format", "媒体预算和格式"],
				[
					"Animated WebP, 600 KB per clip, 3 MB per release, up to five highlights; GPUI plays animated WebP and the app decodes it with the image crate",
					"动画 WebP，每段 600 KB，每版 3 MB，最多五个亮点；GPUI 能播放动画 WebP，应用用 image crate 解码",
				],
			],
			[
				[
					"Recording FrameEver's own window on the test profile for interface clips",
					"用测试配置录 FrameEver 自己的窗口来做界面短片",
				],
				[
					"No. Interface clips are rendered from our design pages; export clips come only from synthetic projects",
					"不录。界面短片从设计页渲染；导出短片只来自合成项目",
				],
			],
		],
	);
};

const renderAll = () => {
	copy();
	copyWhatsNew();
	paint();
	paintWhatsNew();
};

document.addEventListener("click", (event) => {
	const wnOption = event.target.closest("[data-wn-tool] [data-v]");
	if (wnOption) {
		wn[wnOption.parentElement.dataset.wnTool] = wnOption.dataset.v;
		for (const button of wnOption.parentElement.children)
			button.classList.toggle("on", button === wnOption);
		enter(wn.tab, false);
		return;
	}
	if (event.target.closest("[data-wn-restart]")) {
		wn.pinned = false;
		enter(0, false);
		return;
	}
	const tab = event.target.closest("[data-wn-tab]");
	if (tab) {
		enter(Number(tab.dataset.wnTab), true);
		return;
	}
	if (event.target.closest("[data-wn-play]")) {
		wn.once = true;
		wn.progress = 0;
		syncWindow();
		post(wn.tab, { cmd: "play", once: true, from: 0 });
		return;
	}
	if (event.target.closest("[data-wn-changes]")) {
		wn.allWindow = true;
		wn.pinned = true;
		syncWindow();
		applyMedia();
		return;
	}
	if (event.target.closest("[data-wn-all]")) {
		wn.allPanel = !wn.allPanel;
		document.getElementById("wn-panel-host").innerHTML = panelBeforeInstall();
		return;
	}
	const option = event.target.closest("[data-tool] [data-v]");
	if (option) {
		s.state = option.dataset.v;
		paint();
		return;
	}
	const policy = event.target.closest("[data-policy]");
	if (policy) {
		s.policy = policy.dataset.policy;
		paint();
	}
});

shell({
	here: "updates",
	depth: 1,
	sections: [
		["places", "Where it shows", "显示位置"],
		["panel", "Update panel", "更新面板"],
		["whats-new", "What's new", "新内容"],
		["settings", "Settings", "设置"],
		["behaviour", "Behaviour", "行为"],
		["inventory", "Where everything went", "功能位置"],
		["references", "References", "参考"],
	],
});
renderAll();
onChange(renderAll);
