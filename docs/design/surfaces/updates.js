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

const LOOP = 6000;
const wn = {
	pick: 0,
	advance: "auto",
	motion: "on",
	playing: false,
	allPanel: false,
	allWindow: false,
};
let wnTimer = 0;

const HEADLINE = [
	"Auto zoom keeps clear of your camera, and the cursor glides into every click.",
	"自动缩放会避开摄像头，光标顺滑地落在每次点击上。",
];

const HIGHLIGHTS = [
	{
		icon: "maximize-2",
		scene: "zoom",
		kind: "clip",
		en: [
			"Zoom around the camera",
			"Auto zoom frames the largest space your camera bubble leaves free.",
		],
		zh: ["缩放避开摄像头", "自动缩放把焦点放进摄像头气泡留出的最大空区。"],
	},
	{
		icon: "mouse-pointer-2",
		scene: "trail",
		kind: "clip",
		en: [
			"Smoother cursor",
			"The cursor trails on a spring and lands on every click.",
		],
		zh: ["更顺的光标", "光标带着弹簧拖尾跟随，每次点击都落在点击的位置。"],
	},
	{
		icon: "monitor",
		scene: "displays",
		kind: "art",
		en: [
			"Areas across displays",
			"Drag from one display to another; they record as one picture.",
		],
		zh: ["跨屏框选", "从一块屏拖到另一块屏，几块屏拼成一个画面录下来。"],
	},
];

const CHANGES = [
	[
		["New", "新增"],
		[
			[
				"Auto zoom frames the space the camera bubble leaves free",
				"自动缩放把焦点放进摄像头气泡留出的空区",
			],
			["The cursor follows on a trailing spring", "光标改成拖尾弹簧跟随"],
			["Recording areas can span several displays", "录制区域可以跨多块显示器"],
		],
	],
	[
		["Improved", "改进"],
		[
			[
				"A held click eases to 0.9 within 500 ms",
				"按住时点击动画 500 毫秒内缓到 0.9",
			],
			[
				"A still cursor no longer doubles the screen's motion blur",
				"静止的光标不再叠加屏幕平移的拖影",
			],
			[
				"Timeline events have a limit, so long recordings open faster",
				"时间线事件有上限，长录制打开更快",
			],
		],
	],
	[
		["Fixed", "修复"],
		[
			[
				"Old projects kept their manual zoom framing",
				"旧项目和手动缩放的取景保持不变",
			],
			[
				"The update prompt no longer hides behind other windows",
				"更新提示不再被其他窗口挡住",
			],
			[
				"Area picker handles drifted after a quick tap",
				"快速轻点后框选手柄跟着鼠标跑",
			],
		],
	],
];
const changeCount = CHANGES.reduce((sum, [, items]) => sum + items.length, 0);

const cursorGlyph = (cls = "") =>
	`<svg class="wn-cursor ${cls}" viewBox="0 0 14 20" aria-hidden="true"><path d="M1 1 L1 16 L5 12.5 L8 19 L10.5 18 L7.5 11.5 L13 11.5 Z"/></svg>`;
const fakeUi = () =>
	`<div class="wn-ui"><i class="wn-ui-bar"></i><i class="wn-ui-side"></i><i class="wn-ui-line l1"></i><i class="wn-ui-line l2"></i><i class="wn-ui-line l3"></i><i class="wn-ui-btn"></i></div>`;
const scenes = {
	zoom: () =>
		`<div class="wn-scene zoom"><div class="wn-shot"><div class="wn-zoomable">${fakeUi()}${cursorGlyph()}<i class="wn-ring"></i></div></div><div class="wn-cam"><i></i></div></div>`,
	trail: () =>
		`<div class="wn-scene trail"><div class="wn-shot">${fakeUi()}${cursorGlyph("g2")}${cursorGlyph("g1")}${cursorGlyph()}<i class="wn-ring"></i></div></div>`,
	displays: () =>
		`<div class="wn-scene displays"><i class="wn-mon a"></i><i class="wn-mon b"></i><i class="wn-sel"></i><span class="wn-chip tnum">3840 × 1080</span><i class="wn-rec"></i></div>`,
};

const still = () => wn.motion === "off" && !wn.playing;
const advancing = () => wn.advance === "auto" && wn.motion === "on";

const allChanges = () =>
	`<div class="wn-all">${CHANGES.map(([[en, zh], items]) => `<div><h4>${L(en, zh)}<small class="tnum">${items.length}</small></h4><ul>${items.map(([ien, izh]) => `<li>${L(ien, izh)}</li>`).join("")}</ul></div>`).join("")}</div>`;

const moreButton = (where, open) =>
	`<button class="wn-more ${open ? "open" : ""}" data-wn-all="${where}">${L("All changes", "全部改动")}<span class="tnum">· ${changeCount}</span>${icon("chevron-down", "sm")}</button>`;

const whatsNewWindow = () => {
	const shown = HIGHLIGHTS[wn.pick];
	const calmNow = still();
	return `<div class="wn-window ${calmNow ? "wn-still" : ""}" role="dialog"><div class="wn-top"><span class="badge klein tnum">${NEW}</span><span class="grow">${L(`Updated to ${NEW}`, `已更新到 ${NEW}`)}</span><button class="btn ghost icon" aria-label="${pick("Close", "关闭")}">${icon("x", "sm")}</button></div><h3 class="wn-headline">${L(...HEADLINE)}</h3><div class="wn-hero" style="--loop:${LOOP}ms">${scenes[shown.scene]()}${calmNow && shown.kind === "clip" ? `<button class="wn-play" data-wn-play aria-label="${pick("Play", "播放")}">${icon("play")}</button>` : ""}</div><div class="wn-rows" style="--loop:${LOOP}ms">${HIGHLIGHTS.map((h, i) => `<button class="wn-row ${i === wn.pick ? "on" : ""}" data-wn-pick="${i}"><span class="wn-tile">${icon(h.icon, "sm")}</span><span><b>${L(h.en[0], h.zh[0])}</b><small>${L(h.en[1], h.zh[1])}</small></span>${i === wn.pick ? `<span class="btn ghost">${L("Try it", "试试")}</span>` : ""}${i === wn.pick && advancing() ? `<span class="wn-bar"><i></i></span>` : ""}</button>`).join("")}</div>${wn.allWindow ? allChanges() : ""}<div class="wn-foot">${moreButton("window", wn.allWindow)}<span class="grow"></span><button class="btn primary">${L("Continue", "继续")}</button></div></div>`;
};

const panelBeforeInstall = () =>
	`<div class="up-panel" role="dialog"><header><b>FrameEver ${NEW}</b><small class="tnum">${L(`You have ${NOW} · Stable · 28 Nov 2026`, `当前 ${NOW} · 正式版 · 2026-11-28`)}</small><button class="btn ghost icon" aria-label="${pick("Close", "关闭")}">${icon("x", "sm")}</button></header><p class="wn-sum">${L(...HEADLINE)}</p><div class="wn-mini">${HIGHLIGHTS.map((h) => `<div><span class="wn-tile">${icon(h.icon, "sm")}</span><span><b>${L(h.en[0], h.zh[0])}</b><small>${L(h.en[1], h.zh[1])}</small></span></div>`).join("")}</div>${wn.allPanel ? allChanges() : ""}<div class="up-acts">${moreButton("panel", wn.allPanel)}<span class="grow"></span><a class="link">${L("Full changelog", "完整更新日志")}${icon("external-link", "sm")}</a></div><div class="up-acts"><button class="btn ghost">${L("Skip this version", "跳过此版本")}</button><span class="grow"></span><button class="btn">${L("Remind me later", "稍后提醒")}</button><button class="btn primary">${L("Download and install", "下载并安装")}</button></div></div>`;

const updatedPill = () =>
	`<div class="bar-row"><span class="grow">FrameEver</span><button class="up-pill">${icon("wand-sparkles", "sm")}${L(`What's new in ${NEW}`, `${NEW} 新内容`)}</button><button class="btn ghost icon" aria-label="${pick("Settings", "设置")}">${icon("settings", "sm")}</button></div><div class="up-body"></div>`;

const wnTool = (key, label, options) =>
	`<div class="tool"><span>${L(...label)}</span><div class="seg" data-wn-tool="${key}">${options.map(([v, en, zh]) => `<button class="${wn[key] === v ? "on" : ""}" data-v="${v}">${L(en, zh)}</button>`).join("")}</div></div>`;

const paintWhatsNew = () => {
	clearTimeout(wnTimer);
	document.getElementById("wn-tools").innerHTML =
		wnTool(
			"motion",
			["Motion", "动效"],
			[
				["on", "Animated", "动画"],
				["off", "Reduced motion", "减少动画"],
			],
		) +
		wnTool(
			"advance",
			["Highlights", "亮点"],
			[
				["auto", "Advance after each loop", "每段播完换下一个"],
				["pinned", "Stay on one", "停在一个"],
			],
		);
	document.getElementById("wn-grid").innerHTML = [
		figure(
			whatsNewWindow(),
			"After Restart to update: the update window opens once as What's new. The list drives the picture; each highlight plays a short muted loop, then the next one starts. Clicking a row stays on it. Try it opens the place where the feature lives. The first two pictures stand for clips rendered by our own export from a synthetic project; the third is flat art drawn in tokens, so it follows the theme",
			"点了“重启以更新”之后：更新窗口以“新内容”打开一次。列表决定上面的画面，每个亮点放一段静音短循环，播完换下一个；点哪一行就停在哪一行。“试试”打开这个功能所在的位置。前两段代表用我们自己的导出从合成项目渲染的短片，第三段是用 token 画的扁平插画，会跟着主题变",
		),
		figure(
			panelBeforeInstall(),
			"Before installing: the update panel shows the headline, the highlights as text and the full list under its own headings, one click away. Nothing besides the manifest is downloaded before you choose to update",
			"安装前：更新面板显示一句话概括、文字版亮点，完整列表保留原来的小标题，点一下展开。你决定更新之前，除了更新清单什么都不下载",
		),
		figure(
			updatedPill(),
			"When the update finished without you pressing Restart to update (FrameEver started in the tray, or you ran the installer yourself), nothing opens. The title bar pill says What's new until you open it",
			"如果更新完成时你没有点“重启以更新”（FrameEver 开机启动到托盘，或者你自己运行了安装包），什么都不弹出。标题栏标签显示“新内容”，直到你打开它",
		),
	].join("");
	if (wn.playing)
		wnTimer = setTimeout(() => {
			wn.playing = false;
			paintWhatsNew();
		}, LOOP);
	else if (advancing())
		wnTimer = setTimeout(() => {
			wn.pick = (wn.pick + 1) % HIGHLIGHTS.length;
			paintWhatsNew();
		}, LOOP);
};

const SOURCE = `## [1.2.0] — 未发布

自动缩放会避开摄像头，光标顺滑地落在每次点击上。

### 亮点
- **缩放避开摄像头**：自动缩放把焦点放进摄像头气泡留出的最大空区
- **更顺的光标**：光标带着弹簧拖尾跟随，每次点击都落在点击的位置
- **跨屏框选**：从一块屏拖到另一块屏，几块屏拼成一个画面录下来

### Highlights
- **Zoom around the camera**: auto zoom frames the largest space your camera bubble leaves free
- **Smoother cursor**: the cursor trails on a spring and lands on every click
- **Areas across displays**: drag from one display to another; they record as one picture

### 新增
- …

### 改进
- …

### 修复
- …`;

const copyWhatsNew = () => {
	text("t-wn", "What's new (proposal)", "新内容（方案）");
	text(
		"l-wn",
		"Today the panel prints the version's CHANGELOG.md section as plain bullets with its headings removed. Recommended: the update panel keeps to text (a headline, up to three highlights, the full list grouped under its headings), and after you press Restart to update the same window opens once as What's new, with a short muted loop for each highlight. The media ships inside the new version: nothing is downloaded for it, nothing is tracked, and the feature is there to try. The content below is sample content.",
		"现在面板把这个版本在 CHANGELOG.md 里的一节去掉小标题，原样列成圆点。推荐：更新面板只放文字（一句话概括、最多三个亮点、按原小标题分组的完整列表）；你点了“重启以更新”之后，同一个窗口以“新内容”打开一次，每个亮点配一段静音短循环。媒体随新版本一起安装：不为它下载任何东西，不记录任何行为，功能就在手边可以试。下面的内容是示例。",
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
					"<b>B. What's new once, after the update restarts</b>",
					"<b>B. 更新重启后显示一次“新内容”</b>",
				],
				[
					"The update window, after your own Restart to update; the title bar pill otherwise. Reopened from Settings → About and the command palette",
					"更新窗口，在你自己点了“重启以更新”之后；否则只在标题栏标签上提示。可从设置 → 关于和命令面板再打开",
				],
				[
					"Bundled in the new version: clips from our own export, flat art in tokens",
					"随新版本打包：我们自己导出的短片，用 token 画的扁平插画",
				],
				[
					'<span class="badge klein">Recommended</span> Nothing to download, works offline, the feature can be tried right away, and media always matches the version. Same moment as VS Code, OBS and Zed',
					'<span class="badge klein">推荐</span> 不用下载，离线可用，功能马上能试，媒体和版本永远对得上。时机和 VS Code、OBS、Zed 相同',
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
					"Not as the main vehicle: many changes have no single control (export, fixes, several displays), and tips spread over sessions never say what changed as a whole. Apple, Fluent and Material advise using them sparingly. Its idea survives as Try it",
					"不作为主要方式：很多改动没有一个对应的控件（导出、修复、多显示器），分散在多次使用里的提示说不清这一版整体改了什么。Apple、Fluent 和 Material 都建议少用。它的思路保留为“试试”按钮",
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
					"Rejected: it reads as a slideshow and hides two of three highlights behind clicks. B keeps every highlight on one view and lets the list drive the picture",
					"放弃：看起来像幻灯片，三个亮点里有两个要点几下才看得到。B 把所有亮点放在同一屏，由列表驱动画面",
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
		"Each version gains a ### 亮点 block and its English twin ### Highlights: one to three lines, each a bold title, a colon and one sentence. The summary line above them is the headline. Both read well on the GitHub Release page as they are. The app picks the block in the UI language and falls back to 亮点; media is matched by position (assets/whats-new/1.mp4, 2.mp4, 3.svg). A version without the block (a patch release) shows no What's new, only the pill's plain update states. The rest of the section is unchanged and is shown under its headings instead of flattened.",
		"每个版本多一个 ### 亮点 块和对应的英文 ### Highlights：一到三行，每行是加粗标题、冒号和一句话。上面那句概括就是大标题。两块在 GitHub Release 页面上原样就好读。应用按界面语言选块，没有时用“亮点”；媒体按顺序对应（assets/whats-new/1.mp4、2.mp4、3.svg）。没有这个块的版本（补丁版）不显示“新内容”。其余内容不变，按原小标题分组显示，不再压成一列。",
	);
	document.getElementById("wn-source").textContent = SOURCE;
	text("t-wn-media", "How a release gets its media", "发版时媒体从哪里来");
	table(
		"wn-media",
		[
			["Kind", "类型"],
			["Use it when", "什么时候用"],
			["How an agent makes it", "agent 怎么做"],
			["Budget", "预算"],
		],
		[
			[
				["Clip", "短片"],
				[
					"The change shows in an exported video: zoom, cursor, captions, backgrounds, camera",
					"改动在导出的视频里看得到：缩放、光标、字幕、背景、摄像头",
				],
				[
					"Build a synthetic demo project from the fixtures in crates/verify, then render it with frameever export to MP4 (H.264, no audio). No screen is recorded and no one's recording is opened",
					"用 crates/verify 里的 fixture 生成合成演示项目，再用 frameever export 渲染成 MP4（H.264，无声）。不录任何屏幕，不打开任何人的录制",
				],
				[
					"960 × 540, 30 fps, 4 to 6 s loop, at most 600 KB",
					"960 × 540，30 fps，4 到 6 秒循环，最多 600 KB",
				],
			],
			[
				["Art", "插画"],
				[
					"The change lives in the interface: library, area picker, settings",
					"改动在界面上：资源库、区域选择、设置",
				],
				[
					"Flat layered SVG drawn from this page's mockup with design tokens, tinted by the theme at runtime, as Zed's announcement illustration is. It moves with the doodle vocabulary the app already has (draw, fade, pop) and the motion tokens",
					"按这个设计页的样子用设计 token 画的分层扁平 SVG，运行时按主题着色，做法同 Zed 的公告插画。动效沿用应用已有的涂鸦词汇（画出、淡入、弹出）和动效 token",
				],
				["At most 20 KB", "最多 20 KB"],
			],
			[
				["Still", "静帧"],
				[
					"Reduced motion is on (Windows animation effects off, macOS Reduce motion)",
					"开了减少动画（Windows 关闭动画效果，macOS 减少动态效果）",
				],
				[
					"A frame from the same export (frameever export-preview), or the art's last frame. A clip shows a Play button over it",
					"同一次导出里的一帧（frameever export-preview），或插画的最后一帧。短片上面放一个播放按钮",
				],
				["At most 60 KB", "最多 60 KB"],
			],
			[
				["Total", "合计"],
				[
					"Only the newest version's media ship; older versions show text in Settings → About",
					"只打包最新版本的媒体；旧版本在设置 → 关于里只显示文字",
				],
				[
					"pnpm fe release checks that each highlight has its media and that the total fits",
					"pnpm fe release 检查每个亮点都有媒体，合计不超预算",
				],
				[
					"At most 1.5 MB per release (the assets folder is about 67 MB today)",
					"每版最多 1.5 MB（现在 assets 文件夹约 67 MB）",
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
					"After the restart the update window opens once as What's new. Continue, Esc or the close button ends it; the version is saved as seen, on this machine only",
					"重启后更新窗口以“新内容”打开一次。点“继续”、按 Esc 或关闭按钮结束；这个版本记为已看过，只存在本机",
				],
			],
			[
				[
					"FrameEver started in the tray, or you ran the installer yourself",
					"FrameEver 开机启动到托盘，或者你自己运行了安装包",
				],
				[
					"Nothing opens. The title bar pill and the tray's first row say What's new until you open it or the next version arrives",
					"什么都不打开。标题栏标签和托盘第一行显示“新内容”，直到你打开它或下一个版本到来",
				],
			],
			[
				[
					"You skipped versions (1.1.4 to 1.2.0)",
					"跨了几个版本（1.1.4 到 1.2.0）",
				],
				[
					"The highlights are the newest version's. All changes lists every version since the last one you saw, newest first",
					"亮点只显示最新版本的。“全部改动”列出你上次看过之后的每个版本，最新的在前",
				],
			],
			[
				["A recording starts while it is open", "打开时开始录制"],
				["The window closes and counts as seen", "窗口关闭，算作已看过"],
			],
			[
				["Reduced motion", "减少动画"],
				[
					"Stills instead of loops, no auto-advance; a clip plays once when you press Play",
					"用静帧代替循环，不自动切换；短片点播放才放一遍",
				],
			],
			[
				["Opening it again", "再次打开"],
				[
					"Settings → About → Changelog shows each version's highlights above its grouped list, and the command palette has What's new",
					"设置 → 关于 → 更新日志在每个版本的分组列表上方显示亮点，命令面板里有“新内容”",
				],
			],
			[
				["First install", "首次安装"],
				["No What's new; onboarding covers it", "不显示“新内容”，由引导负责"],
			],
		],
	);
	text("t-wn-decide", "Needs your decision", "需要你决定");
	table(
		"wn-decide",
		[
			["Question", "问题"],
			["Recommended", "建议"],
		],
		[
			[
				[
					"English highlights. The changelog is Chinese only, so the English UI shows Chinese notes today",
					"英文亮点。更新日志只有中文，所以现在英文界面显示的也是中文说明",
				],
				[
					"Write ### Highlights beside ### 亮点 (three lines per release); the rest stays Chinese",
					"在 ### 亮点 旁边写 ### Highlights（每版三行），其余仍只写中文",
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
				["Try it targets", "“试试”打开哪里"],
				[
					"One place per highlight (an editor tab, the area picker, a settings group); leave the button out when there is none",
					"每个亮点一个位置（编辑器的某个标签页、区域选择、某个设置组）；没有就不放按钮",
				],
			],
			[
				["Media budget and playback", "媒体预算和播放"],
				[
					"1.5 MB per release, MP4 played by the player the library already uses",
					"每版 1.5 MB，MP4 用资源库现有的播放器播放",
				],
			],
			[
				[
					"Recording FrameEver's own window on the test profile for interface clips",
					"用测试配置录 FrameEver 自己的窗口来做界面短片",
				],
				[
					"No; interface changes get art. Clips come only from exports of synthetic projects",
					"不录；界面改动用插画。短片只来自合成项目的导出",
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
		wn.playing = false;
		paintWhatsNew();
		return;
	}
	const row = event.target.closest("[data-wn-pick]");
	if (row) {
		wn.pick = Number(row.dataset.wnPick);
		wn.advance = "pinned";
		wn.playing = false;
		paintWhatsNew();
		return;
	}
	if (event.target.closest("[data-wn-play]")) {
		wn.playing = true;
		paintWhatsNew();
		return;
	}
	const all = event.target.closest("[data-wn-all]");
	if (all) {
		const key = all.dataset.wnAll === "panel" ? "allPanel" : "allWindow";
		wn[key] = !wn[key];
		paintWhatsNew();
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
