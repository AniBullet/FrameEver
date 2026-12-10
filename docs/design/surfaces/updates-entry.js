(() => {
	const { L, icon, pick, onChange } = FE;
	const NEW = "1.2.4";
	const PERCENT = 42;
	const e = { state: "available" };

	const entryStates = [
		["available", "Available", "有新版本"],
		["downloading", "Downloading", "下载中"],
		["ready", "Ready", "已就绪"],
		["failed", "Failed", "失败"],
		["whatsnew", "What's new", "新内容"],
	];

	const glyph = {
		min: `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1 5h8" stroke="currentColor"/></svg>`,
		close: `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1 1l8 8M9 1l-8 8" stroke="currentColor"/></svg>`,
	};

	const tb = (name, title) =>
		`<button class="en-tb" title="${title}">${icon(name, "sm")}</button>`;

	const pillText = () =>
		({
			available: [`${NEW} available`, `${NEW} 可用`],
			downloading: [`Downloading ${PERCENT}%`, `正在下载 ${PERCENT}%`],
			ready: ["Restart to update", "重启以更新"],
			failed: ["Update failed", "更新失败"],
			whatsnew: [`What's new in ${NEW}`, `${NEW} 新内容`],
		})[e.state];

	const pillIcon = () =>
		({
			available: "download",
			downloading: "download",
			ready: "refresh-cw",
			failed: "triangle-alert",
			whatsnew: "wand-sparkles",
		})[e.state];

	const squashedPill = () =>
		`<span class="en-squash ${e.state === "failed" ? "failed" : ""}">${icon(pillIcon(), "sm")}<span>${L(...pillText())}</span></span>`;

	const squareButton = () =>
		`<button class="en-tb en-has-dot" title="${pick(...pillText())}">${icon(pillIcon(), "sm")}${e.state === "downloading" ? "" : `<i class="en-dot ${e.state === "failed" ? "danger" : ""}"></i>`}</button>`;

	const titleBar = (extra) =>
		`<div class="en-title"><span class="en-logo"></span><span>FrameEver</span><span class="en-grow"></span>${extra}${tb("image", pick("Screenshot", "截图"))}${tb("scan-text", pick("Teleprompter", "提词器"))}${tb("circle-question-mark", pick("Help & Tour", "帮助和引导"))}<button class="en-cap">${glyph.min}</button><button class="en-cap">${glyph.close}</button></div>`;

	const gearDot = () => {
		if (e.state === "downloading") return "";
		return `<i class="en-dot ${e.state === "failed" ? "danger" : ""}"></i>`;
	};

	const gearTip = () =>
		({
			available: [`Settings · ${NEW} available`, `设置 · ${NEW} 可用`],
			downloading: ["Settings", "设置"],
			ready: [`Settings · Restart to update to ${NEW}`, `设置 · 重启以更新到 ${NEW}`],
			failed: ["Settings · Update failed", "设置 · 更新失败"],
			whatsnew: [`Settings · What's new in ${NEW}`, `设置 · ${NEW} 新内容`],
		})[e.state];

	const footer = (dot) =>
		`<div class="en-foot"><button class="en-tb en-has-dot ${dot ? "hot" : ""}">${icon("settings", "sm")}${dot ? gearDot() : ""}</button><span class="en-grow en-note">${L("Mic on · System audio", "麦克风已开 · 系统声音")}</span><button class="en-lib">${L("Library", "资源库")}${icon("chevron-right", "sm")}</button></div>`;

	const body = () =>
		`<div class="en-body"><div class="en-ph"></div><div class="en-ph"></div><div class="en-ph short"></div><div class="en-start">${L("Start recording", "开始录制")}</div></div>`;

	const win = (titleExtra, dot, tip) =>
		`<div class="en-win">${titleBar(titleExtra)}${body()}${footer(dot)}${tip ? `<span class="tooltip en-tip">${L(...gearTip())}</span>` : ""}</div>`;

	const aboutAction = () =>
		({
			available: `<button class="btn">${L(`See ${NEW}`, `查看 ${NEW}`)}</button>`,
			downloading: `<span class="hint tnum">${L(`Downloading ${PERCENT}%`, `正在下载 ${PERCENT}%`)}</span>`,
			ready: `<button class="btn primary">${L("Restart to update", "重启以更新")}</button>`,
			failed: `<button class="btn">${L("Try again", "再试一次")}</button>`,
			whatsnew: `<button class="btn">${L("Check for updates", "检查更新")}</button>`,
		})[e.state];

	const aboutStatus = () =>
		({
			available: [`${NEW} is available`, `${NEW} 已发布`],
			downloading: [`Downloading ${NEW}`, `正在下载 ${NEW}`],
			ready: [`${NEW} is downloaded`, `${NEW} 已下载好`],
			failed: ["Couldn't download the update", "更新下载失败"],
			whatsnew: [`Updated to ${NEW}`, `已更新到 ${NEW}`],
		})[e.state];

	const about = () => {
		const badge =
			e.state === "downloading"
				? ""
				: `<i class="en-dot inline ${e.state === "failed" ? "danger" : ""}"></i>`;
		const news =
			e.state === "whatsnew"
				? `<div class="en-row news"><span class="en-grow"><b>${L("Changelog", "更新日志")}</b><small>${L(`${NEW} opened`, `${NEW} 已展开`)}</small></span></div>`
				: "";
		return `<div class="en-settings"><div class="menu en-side"><button><span class="grow">${L("General", "通用")}</span></button><button><span class="grow">${L("Shortcuts", "快捷键")}</span></button><button class="on"><span class="grow">${L("About", "关于")}</span>${badge}</button></div><div class="en-page">${news}<div class="en-row"><span class="en-grow"><b>FrameEver 1.2.3</b><small class="${e.state === "failed" ? "danger" : ""}">${L(...aboutStatus())}</small></span>${aboutAction()}</div>${e.state === "downloading" ? `<div class="progress"><i style="width:${PERCENT}%"></i></div>` : ""}</div></div>`;
	};

	const card = (tag, cls, en, zh, html, noteEn, noteZh) =>
		`<figure class="en-card ${cls}"><div class="en-tag">${tag}</div><b>${L(en, zh)}</b><div class="place">${html}</div><figcaption>${L(noteEn, noteZh)}</figcaption></figure>`;

	const rows = [
		[
			["Glance at it", "看一眼就懂"],
			["Clipped icon, no meaning", "图标被裁，看不出意思"],
			["Icon only; needs a tooltip", "只有图标，要靠悬停提示"],
			["Dot on Settings, words in tooltip and About", "设置上一个点，文字在提示和“关于”里"],
		],
		[
			["Title bar", "标题栏"],
			["Crowded, layout shifts", "挤，布局会跳"],
			["Four icons, still crowded", "四个图标，还是挤"],
			["Unchanged in every state", "任何状态都不变"],
		],
		[
			["Seen in", "谁在用"],
			["—", "—"],
			["Discord (green download)", "Discord（绿色下载图标）"],
			["VS Code, Obsidian, Zed, Raycast", "VS Code、Obsidian、Zed、Raycast"],
		],
		[
			["Ready to restart", "已就绪待重启"],
			["Pill", "标签"],
			["Icon", "图标"],
			["Dot, tray row and one notification", "点、托盘一行、一条通知"],
		],
		[
			["Work", "改动量"],
			["—", "—"],
			["Small", "小"],
			["Small: Settings already has a dot for Agent tools", "小：设置按钮已经有给 Agent 工具用的点"],
		],
	];

	const compare = () =>
		`<table class="inv"><thead><tr><th></th><th>${L("A · Now", "A · 现在")}</th><th>${L("B · Square icon", "B · 方形图标")}</th><th>${L("C · Dot on Settings (recommended)", "C · 设置小圆点（推荐）")}</th></tr></thead><tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${L(...c)}</td>`).join("")}</tr>`).join("")}</tbody></table>`;

	const render = () => {
		document.getElementById("t-entry").innerHTML = L(
			"Title bar entry: three options",
			"标题栏更新入口：三个方案",
		);
		document.getElementById("l-entry").innerHTML = L(
			"The main window is 330 px wide. After the screenshot, teleprompter and help icons there is about 22 px left, so the pill shrinks below its own icon and padding: the icon is clipped and sits off centre. The owner picked C (AniBullet/FrameEver#303). Pick a state to see all three options change.",
			"主窗口宽 330 px，标题栏放下截图、提词器、帮助三个图标后只剩约 22 px，标签被压得比自己的图标加内边距还窄，图标被裁掉一块、偏在左边。产品负责人选了 C（AniBullet/FrameEver#303）。选一个状态，三个方案一起变。",
		);
		document.getElementById("entry-tools").innerHTML =
			`<div class="tool"><span>${L("State", "状态")}</span><div class="seg" data-entry>${entryStates.map(([v, en, zh]) => `<button class="${e.state === v ? "on" : ""}" data-ev="${v}">${L(en, zh)}</button>`).join("")}</div></div>`;
		document.getElementById("entry-grid").innerHTML = [
			card(
				"A",
				"",
				"Now: pill in the title bar",
				"现在：标题栏标签",
				win(squashedPill(), false, false),
				"Reproduces the bug: the pill gets the leftover 22 px, its 8 px padding pushes the 14 px icon left and the edge clips it.",
				"问题重现：标签只分到剩下的 22 px，左边 8 px 内边距把 14 px 图标推到左边，右边被裁掉。",
			),
			card(
				"B",
				"",
				"Fix it: a 28 px square icon button",
				"修好它：28 px 方形图标按钮",
				win(squareButton(), false, false),
				"Same size as the other title icons, icon centred, a dot for attention. Centred, but a fourth icon in a crowded row, and a download arrow alone is easy to misread as \"export\".",
				"和其他标题栏图标一样大，图标居中，加一个点提醒。居中了，但标题栏变成四个图标，而且单独一个下载箭头容易被当成“导出”。",
			),
			card(
				"C",
				"pick",
				"Recommended: dot on Settings, update in About",
				"推荐：设置按钮小圆点，在“关于”里更新",
				win("", true, true),
				"The title bar never changes. A Klein blue dot on Settings (red when it failed); its tooltip says why. Clicking it opens Settings › About instead of the last page.",
				"标题栏永远不变。设置按钮上一个克莱因蓝的点（失败时红色），悬停提示说明原因。有点时点设置直接打开“关于”，而不是上次的页面。",
			),
			card(
				"C",
				"pick",
				"Where the dot leads: Settings › About",
				"小圆点通向：设置 › 关于",
				about(),
				"The Version row keeps its one action for the state; See opens the update panel. For What's new, the changelog on the same page is already open at the new version.",
				"“版本”这一行保留当前状态唯一的操作，“查看”打开更新面板。新内容就看同一页的更新日志，新版本那一节已经展开。",
			),
		].join("");
		document.getElementById("entry-compare").innerHTML = compare();
		document.getElementById("t-entry-rules").innerHTML = L("Rules for option C", "方案 C 的规则");
		document.getElementById("entry-rules").innerHTML = `<ul class="en-rules">${[
			[
				"One dot, one meaning: \"something in Settings needs a look\". Update, failure, What's new and the existing Agent tools notice share it; Settings opens the page that needs it, update first.",
				"一个点只表示“设置里有东西要看”。更新、失败、新内容和现有的 Agent 工具提醒共用它；点设置打开需要看的那一页，更新优先。",
			],
			[
				"No dot while downloading: nothing for you to do yet. The tray shows progress; About shows the bar.",
				"下载中不显示点：这时你还不用做什么。托盘显示进度，“关于”里有进度条。",
			],
			[
				"The dot goes away once you open About, after Remind me later or Skip this version, and comes back for the next version.",
				"打开“关于”、点了“稍后提醒”或“跳过此版本”后点消失，下个版本再出现。",
			],
			[
				"The Library window uses the same Settings button, so it gets the same dot. Its title bar pill goes too.",
				"资源库窗口用的是同一个设置按钮，自动有同一个点。它标题栏上的标签也一起去掉。",
			],
			[
				"Tray dot, tray row and one system notification per version stay as they are.",
				"托盘上的点、托盘菜单那一行、每个版本一条系统通知，保持不变。",
			],
		]
			.map((r) => `<li>${L(...r)}</li>`)
			.join("")}</ul>`;
	};

	document.addEventListener("click", (event) => {
		const option = event.target.closest("[data-entry] [data-ev]");
		if (!option) return;
		e.state = option.dataset.ev;
		render();
	});

	render();
	onChange(render);
})();
