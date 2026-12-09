const { L, icon, pick, shell, onChange } = FE;

const s = { agents: true, scenario: "upgrade", dot: true, tip: "" };

const check = (on) =>
	`<span class="check ${on ? "on" : ""}">${icon("check", "sm")}</span>`;

const installerCard = () => {
	const path = s.agents;
	return `<div class="opts-card">
		<label class="opt" data-toggle="desktop">${check(true)}<span>${L("Desktop shortcut", "桌面快捷方式")}</span></label>
		<label class="opt" data-toggle="start">${check(true)}<span>${L("Start menu shortcut", "开始菜单快捷方式")}</span></label>
		<label class="opt${path ? " locked" : ""}" data-toggle="path">${check(true)}<span>${L("Add frameever to PATH", "把 frameever 加入 PATH")}<small>${L("Run the CLI from any terminal.", "在任意终端里运行 CLI。")}</small></span></label>
		<div class="opt-wrap"><label class="opt" data-toggle="agents">${check(s.agents)}<span>${L("Let AI agents use FrameEver", "让 AI agent 使用帧刻")}</span></label><div class="tooltip" role="tooltip">${L("Installs the FrameEver skill; remove it in Settings", "安装 frameever skill，可在设置中移除")}</div></div>
	</div>`;
};

const readers = {
	shared: [
		["codex", "Codex"],
		["cursor", "Cursor"],
		["copilot", "GitHub Copilot"],
		["gemini", "Gemini CLI"],
		["opencode", "OpenCode"],
		["amp", "Amp"],
		["cline", "Cline"],
		["roo", "Roo Code"],
		["kilo", "Kilo Code"],
		["windsurf", "Windsurf"],
		["kiro", "Kiro"],
		["goose", "goose"],
		["qwen", "Qwen Code"],
		["droid", "Factory Droid"],
		["junie", "Junie"],
	],
	claude: [
		["claude", "Claude Code"],
		["cursor", "Cursor"],
		["opencode", "OpenCode"],
		["amp", "Amp"],
		["goose", "goose"],
	],
	antigravity: [["antigravity", "Antigravity"]],
};

const places = [
	["shared", "Common folder", "通用目录", "~/.agents/skills"],
	["claude", "Claude Code", "Claude Code", "~/.claude/skills"],
	["antigravity", "Antigravity", "Antigravity", "~/.gemini/config/skills"],
];

const scenarios = {
	upgrade: { detected: ["claude", "codex", "cursor"], installed: [], custom: false },
	shared: { detected: ["claude", "codex", "cursor", "gemini"], installed: ["shared"], custom: false },
	all: { detected: ["claude", "codex", "cursor", "gemini"], installed: ["shared", "claude"], custom: true },
};

const tipped = (key, body, tip, cls = "") =>
	`<span class="tipped ${cls}" tabindex="0" data-tipkey="${key}">${body}${s.tip === key ? `<span class="tooltip" role="tooltip"><span>${tip}</span></span>` : ""}</span>`;

const statusIcon = (key, on) =>
	tipped(
		`status-${key}`,
		icon(on ? "circle-check" : "circle"),
		on ? L("Installed", "已安装") : L("Not installed", "未安装"),
		`status ${on ? "on" : ""}`,
	);

const readerLine = (id) => {
	const sc = scenarios[s.scenario];
	const list = readers[id];
	const found = list.filter(([agent]) => sc.detected.includes(agent));
	const rest = list.filter(([agent]) => !sc.detected.includes(agent));
	const names = found.map(([, name]) => `<span class="reader">${name}</span>`).join("");
	if (!found.length && list.length <= 3) {
		return `<div class="readers">${list.map(([, name]) => `<span class="reader more">${name}</span>`).join("")}</div>`;
	}
	const more = rest.length
		? tipped(
				`more-${id}`,
				found.length ? `+${rest.length}` : L(`${rest.length} agents`, `${rest.length} 个 agent`),
				rest.map(([, name]) => name).join(L(", ", "、")),
				"reader more",
			)
		: "";
	return `<div class="readers">${names}${more}</div>`;
};

const placeRow = ([id, en, zh, path]) => {
	const on = scenarios[s.scenario].installed.includes(id);
	const button = on
		? `<button class="btn ghost">${L("Remove", "移除")}</button>`
		: `<button class="btn">${L("Install", "安装")}</button>`;
	return `<div class="place"><div class="place-main"><span class="place-name">${L(en, zh)}</span><code class="place-path">${path}</code>${readerLine(id)}</div><span class="ctl">${statusIcon(id, on)}${button}</span></div>`;
};

const customRow = () =>
	`<div class="place"><div class="place-main"><span class="place-name">${icon("folder", "sm")}<span>D:\\tools\\my-agent\\skills</span></span></div><span class="ctl">${statusIcon("custom", true)}<button class="btn ghost">${L("Remove", "移除")}</button></span></div>`;

const settingsCard = () =>
	`<div class="group-card"><h3>${L("Command line", "命令行")}</h3>
	<div class="set-row"><span class="label"><span>${L("frameever command", "frameever 命令")}</span><small>${L("For terminals, scripts and AI agents.", "用于终端、脚本和 AI agent。")}</small></span><span class="ctl"><button class="btn ghost">${L("Remove", "移除")}</button><button class="btn primary">${L("Repair", "修复")}</button></span></div></div>
	<div class="group-card"><h3>${L("AI agent skill", "AI agent skill")}</h3>
	<div class="places">${places.map(placeRow).join("")}${scenarios[s.scenario].custom ? customRow() : ""}</div>
	<div class="add-row"><button class="btn ghost">${icon("plus", "sm")}${L("Add folder…", "添加文件夹…")}</button></div></div>`;

const titleBar = (dot) =>
	`<div class="mini-title"><span class="mini-logo"></span><span class="mini-name">FrameEver</span><span class="mini-icons"><span class="mini-icon">${icon("layout-grid")}</span><span class="mini-icon dot-host">${icon("settings")}${dot ? `<span class="attention-dot"></span>` : ""}</span></span></div>`;

const seg = (key, items) =>
	`<div class="tool"><span>${items.label}</span><div class="seg" data-tool="${key}">${items.options
		.map(
			([v, en, zh]) =>
				`<button class="${String(s[key]) === String(v) ? "on" : ""}" data-v="${v}">${L(en, zh)}</button>`,
		)
		.join("")}</div></div>`;

const table = (id, head, list) => {
	const cell = (c) => (Array.isArray(c) ? L(...c) : c);
	document.getElementById(id).innerHTML =
		`<table class="inv"><thead><tr>${head.map((h) => `<th>${L(...h)}</th>`).join("")}</tr></thead><tbody>${list.map((r) => `<tr>${r.map((c) => `<td>${cell(c)}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
};
const text = (id, en, zh) => {
	document.getElementById(id).innerHTML = L(en, zh);
};

const paint = () => {
	document.getElementById("installer-tools").innerHTML = seg("agents", {
		label: L("Let AI agents use FrameEver", "让 AI agent 使用帧刻"),
		options: [
			[true, "On", "开"],
			[false, "Off", "关"],
		],
	});
	document.getElementById("installer-stage").innerHTML =
		`<figure>${installerCard()}<figcaption>${L("Options on a fresh install. On by default; while it is on, PATH is on and dimmed. Turning it off frees PATH.", "全新安装的选项。默认勾选；勾选时 PATH 保持开启并变暗，取消后 PATH 可自由切换。")}</figcaption></figure>`;
	document.getElementById("dot-tools").innerHTML = seg("dot", {
		label: L("State", "状态"),
		options: [
			[true, "Not decided yet", "还没处理"],
			[false, "Installed or seen", "已安装或已看过"],
		],
	});
	document.getElementById("dot-stage").innerHTML =
		`<figure>${titleBar(s.dot)}<figcaption>${L("Main window and library title bar. The dot sits on the Settings icon; Settings then opens on Advanced.", "主窗口和资源库标题栏。圆点在设置图标上，点开设置直接到“高级”。")}</figcaption></figure>`;
	document.getElementById("settings-tools").innerHTML = seg("scenario", {
		label: L("State", "状态"),
		options: [
			["upgrade", "Upgraded, nothing installed", "升级后，什么都没装"],
			["shared", "Common folder installed", "已装通用目录"],
			["all", "Two folders and one of your own", "两个目录和一个自选文件夹"],
		],
	});
	document.getElementById("settings-stage").innerHTML =
		`<figure class="stack">${settingsCard()}<figcaption>${L("Settings › Advanced. One row per folder an agent reads skills from, not one per agent. Under each folder, the agents found on this computer by name; hover +N for the others that read it.", "设置 › 高级。每行是 agent 读取 skill 的一个文件夹，而不是一个 agent。文件夹下面列出这台电脑上找到的、会读它的 agent；悬停 +N 看其余的。")}</figcaption></figure>`;
};

const copy = () => {
	text("t-installer", "Installer option", "安装器选项");
	text(
		"l-installer",
		"One checkbox in Options. The installer only records the choice; FrameEver installs the skill the next time it starts.",
		"选项里多一个复选框。安装器只记录选择，帧刻下次启动时安装 skill。",
	);
	text("t-dot", "Settings dot", "设置圆点");
	text(
		"l-dot",
		"People who updated in the app never saw the installer's checkbox. A dot on the Settings icon leads them to the skill once.",
		"在应用里更新的人没见过安装器的复选框。设置图标上的圆点引导他们去装一次。",
	);
	text("t-settings", "Settings", "设置");
	text(
		"l-settings",
		"Its own group under Command line. Each row is a folder, its path, the agents that read it, a status icon with a tooltip, and Install or Remove. Add folder… puts the skill anywhere else.",
		"在“命令行”下面单独一组。每行是一个文件夹：名称、路径、会读它的 agent、带提示的状态图标，以及安装或移除。“添加文件夹…”可以装到任何别的位置。",
	);
	text("t-rules", "Rules", "规则");
	text(
		"l-rules",
		"What the installer, the app and the CLI do with the skill.",
		"安装器、应用和 CLI 怎样处理 skill。",
	);
	table(
		"rule-table",
		[
			["Rule", "规则"],
			["Behaviour", "行为"],
		],
		[
			[
				["One skill", "只有一个 skill"],
				[
					"Open Agent Skills format, named frameever. It says when to use the frameever command and sends the agent to frameever guide --json. No MCP server.",
					"开放的 Agent Skills 格式，名为 frameever。说明什么时候用 frameever 命令，并指向 frameever guide --json。没有 MCP 服务器。",
				],
			],
			[
				["Folders, not agents", "按文件夹，不按 agent"],
				[
					"Most agents read ~/.agents/skills, so one copy there reaches 15 of them. Claude Code reads only ~/.claude/skills, Antigravity only ~/.gemini/config/skills. Installing per agent would put the same skill in front of Cursor, OpenCode, Amp and goose twice.",
					"大多数 agent 都读 ~/.agents/skills，放一份就覆盖其中 15 个。Claude Code 只读 ~/.claude/skills，Antigravity 只读 ~/.gemini/config/skills。按 agent 一个个装，会让 Cursor、OpenCode、Amp、goose 看到两份同样的 skill。",
				],
			],
			[
				["Which agents are listed", "列出哪些 agent"],
				[
					"An agent counts as found when its config folder exists (~/.cursor, ~/.gemini and so on). Found agents are named under the folder; the rest wait behind +N.",
					"agent 的配置文件夹存在（~/.cursor、~/.gemini 等）就算找到。找到的直接写名字，其余收在 +N 里。",
				],
			],
			[
				["Your own folders", "自选文件夹"],
				[
					"Add folder… picks a skills folder; the skill goes to <folder>/frameever/SKILL.md and the folder is remembered. Remove deletes that copy and forgets the folder.",
					"“添加文件夹…”选一个 skills 文件夹，skill 写到 <文件夹>/frameever/SKILL.md，并记住这个文件夹。移除会删掉这份并忘记它。",
				],
			],
			[
				["Installer", "安装器"],
				[
					"Checked by default on a fresh install, never asked again on an update. Checked also turns PATH on. On its next start the app installs into the first folder each found agent reads, so a machine with only Cursor gets one copy in the shared folder.",
					"全新安装默认勾选，更新时不再询问。勾选同时打开 PATH。应用下次启动时，装到每个找到的 agent 首先读取的文件夹，所以只装了 Cursor 的电脑只在通用目录放一份。",
				],
			],
			[
				["Upgraders", "升级用户"],
				[
					"Nothing is installed without asking. When the skill is in no folder, at least one agent is found and the person has not decided, the Settings icon in the main window and the library carries a dot, and Settings opens on Advanced. Opening Advanced or installing anywhere clears it for good.",
					"不会不问就装。skill 不在任何文件夹、至少找到一个 agent、本人也还没处理时，主窗口和资源库的设置图标上显示圆点，点开设置直接到“高级”。打开“高级”或装到任何位置后，圆点永久消失。",
				],
			],
			[
				["After an update", "更新之后"],
				[
					"On every start the app rewrites the copies it finds when they differ from the bundled skill, in your own folders too. Copies older versions left in ~/.codex/skills or ~/.cursor/skills move to ~/.agents/skills. It never adds a copy that was not there.",
					"每次启动，应用发现副本和内置 skill 不同就重写，自选文件夹也一样。旧版本放在 ~/.codex/skills 或 ~/.cursor/skills 的副本挪到 ~/.agents/skills。不会新增原来没有的副本。",
				],
			],
			[
				["Uninstalling FrameEver", "卸载帧刻"],
				[
					"The uninstaller runs frameever agents remove, which deletes only SKILL.md files named frameever in the folders above and your own folders. Other skills and files stay.",
					"卸载程序运行 frameever agents remove，只删除上述文件夹和自选文件夹里名为 frameever 的 SKILL.md。其他 skill 和文件不动。",
				],
			],
			[
				["By hand", "手动"],
				[
					"frameever agents list; frameever agents install --target agents|claude|antigravity|<agent> or --folder <path>; frameever agents remove [--target … | --folder …]; --dry-run previews.",
					"frameever agents list；frameever agents install --target agents|claude|antigravity|<agent> 或 --folder <路径>；frameever agents remove [--target … | --folder …]；--dry-run 只预览。",
				],
			],
		],
	);
	text("t-inv", "Where everything went", "功能位置");
	text(
		"l-inv",
		"Every agent entry point the CLI and Settings had before, and where it is now.",
		"CLI 和设置以前给 agent 的每个入口，现在在哪。",
	);
	table(
		"inv-table",
		[
			["Before", "以前"],
			["Now", "现在"],
		],
		[
			[
				["Settings rows for Claude Code, Codex and Cursor", "设置里 Claude Code、Codex、Cursor 三行"],
				["One row per folder; Codex and Cursor are covered by the shared folder.", "每个文件夹一行；Codex 和 Cursor 由通用目录覆盖。"],
			],
			[
				["agents install --target claude|codex|cursor", "agents install --target claude|codex|cursor"],
				["Still accepted: an agent id installs into the folder it reads first. Folder ids and --folder are new.", "仍然可用：agent id 装到它首先读取的文件夹。新增文件夹 id 和 --folder。"],
			],
			[
				["Copies in ~/.codex/skills and ~/.cursor/skills", "~/.codex/skills 和 ~/.cursor/skills 里的副本"],
				["Moved to ~/.agents/skills on the next start.", "下次启动时挪到 ~/.agents/skills。"],
			],
			[
				["frameever mcp serve and the MCP tools", "frameever mcp serve 和 MCP 工具"],
				["Removed. The skill and frameever guide --json replace it.", "已删除。由 skill 和 frameever guide --json 取代。"],
			],
			[
				["frameever-demo skill", "frameever-demo skill"],
				["Removed.", "已删除。"],
			],
		],
	);
	text("t-ref", "References", "参考");
	text("l-ref", "What the surface follows. Folder facts checked against each agent's own docs on 2026-12-10.", "这个界面参考了什么。文件夹信息于 2026-12-10 按各 agent 官方文档核对。");
	table(
		"ref-table",
		[
			["Source", "来源"],
			["Used for", "用在哪"],
		],
		[
			[
				["Agent Skills format (agentskills.io)", "Agent Skills 格式（agentskills.io）"],
				["The skill's frontmatter and layout.", "skill 的 frontmatter 和结构。"],
			],
			[
				["vercel-labs/skills (npx skills)", "vercel-labs/skills（npx skills）"],
				["Its agent table and the shared ~/.agents/skills folder. It installs per agent and does not notice agents that read two folders; this page installs per folder instead.", "它的 agent 表和通用的 ~/.agents/skills。它按 agent 安装，没发现有些 agent 会读两个文件夹；这里改为按文件夹安装。"],
			],
			[
				["Docs of Codex, Cursor, Copilot CLI, Gemini CLI, Antigravity, OpenCode, Amp, Cline, Roo, Kilo, Windsurf, Kiro, goose, Qwen, Droid, Junie", "Codex、Cursor、Copilot CLI、Gemini CLI、Antigravity、OpenCode、Amp、Cline、Roo、Kilo、Windsurf、Kiro、goose、Qwen、Droid、Junie 的文档"],
				["Which folders each agent reads.", "每个 agent 读哪些文件夹。"],
			],
			[
				["Settings rows of this app", "本应用现有的设置行"],
				["Name left, one control group right; status as an icon with a tooltip.", "名称在左，控件在右；状态用图标加提示。"],
			],
		],
	);
};

const renderAll = () => {
	copy();
	paint();
};

document.addEventListener("click", (event) => {
	const option = event.target.closest("[data-tool] [data-v]");
	if (option) {
		const key = option.parentElement.dataset.tool;
		s[key] = key === "agents" || key === "dot" ? option.dataset.v === "true" : option.dataset.v;
		paint();
		return;
	}
	const toggle = event.target.closest("[data-toggle=agents]");
	if (toggle) {
		s.agents = !s.agents;
		paint();
	}
});

const setTip = (key) => {
	if (key !== s.tip) {
		s.tip = key;
		paint();
	}
};
document.addEventListener("mouseover", (event) => {
	const host = event.target.closest("[data-tipkey]");
	setTip(host ? host.dataset.tipkey : "");
});
document.addEventListener("focusin", (event) => {
	const host = event.target.closest("[data-tipkey]");
	setTip(host ? host.dataset.tipkey : "");
});

shell({
	here: "agents",
	depth: 1,
	sections: [
		["installer", "Installer option", "安装器选项"],
		["dot", "Settings dot", "设置圆点"],
		["settings", "Settings", "设置"],
		["rules", "Rules", "规则"],
		["inventory", "Where everything went", "功能位置"],
		["references", "References", "参考"],
	],
});
renderAll();
onChange(renderAll);
