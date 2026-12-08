const { L, icon, pick, shell, onChange } = FE;

const s = { agents: true, scenario: "none", tip: "" };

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

const agentNames = [
	["claude", "Claude Code"],
	["codex", "Codex"],
	["cursor", "Cursor"],
];

const scenarios = {
	none: { claude: "none", codex: "none", cursor: "none" },
	claude: { claude: "own", codex: "none", cursor: "shared" },
	all: { claude: "own", codex: "own", cursor: "shared" },
	cursor: { claude: "none", codex: "none", cursor: "own" },
};

const statusIcon = (state, name) => {
	const tip =
		state === "own"
			? L("Installed", "已安装")
			: state === "shared"
				? L("Installed through Claude Code", "已通过 Claude Code 安装")
				: L("Not installed", "未安装");
	return `<span class="status ${state === "own" ? "on" : ""}" tabindex="0" aria-label="${name}">${icon(state === "none" ? "circle" : "circle-check")}${s.tip === name ? `<span class="tooltip" role="tooltip">${tip}</span>` : ""}</span>`;
};

const agentLine = ([id, name]) => {
	const state = scenarios[s.scenario][id];
	const button =
		state === "shared"
			? ""
			: state === "own"
				? `<button class="btn">${L("Remove", "移除")}</button>`
				: `<button class="btn primary">${L("Install", "安装")}</button>`;
	return `<div class="agent-line"><span>${name}</span><span class="ctl" style="display:flex;gap:12px;align-items:center" data-tip="${name}">${statusIcon(state, name)}${button}</span></div>`;
};

const settingsCard = () =>
	`<div class="group-card"><h3>${L("Command line", "命令行")}</h3>
	<div class="set-row"><span class="label"><span>${L("frameever command", "frameever 命令")}</span><small>${L("For terminals, scripts and AI agents.", "用于终端、脚本和 AI agent。")}</small></span><span class="ctl"><button class="btn ghost">${L("Remove", "移除")}</button><button class="btn primary">${L("Repair", "修复")}</button></span></div>
	<div class="set-row" style="align-items:flex-start;flex-direction:column"><span class="label"><span>${L("AI agents", "AI agent")}</span><small>${L("Installs the FrameEver skill so agents can use frameever.", "安装 frameever skill，agent 就能使用 frameever。")}</small></span><div class="agent-lines" style="width:100%">${agentNames.map(agentLine).join("")}</div></div></div>`;

const titleBar = (dot) =>
	`<div class="title-bar"><span class="grow" style="padding:0 8px">FrameEver</span><span class="title-icon">${icon("image")}</span><span class="title-icon">${icon("scan-text")}</span><span class="title-icon">${icon("circle-question-mark")}</span><span class="title-icon" aria-label="${pick("Settings", "设置")}">${icon("settings")}${dot ? '<i class="dot"></i>' : ""}</span></div>`;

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
	document.getElementById("settings-tools").innerHTML = seg("scenario", {
		label: L("State", "状态"),
		options: [
			["none", "Nothing installed", "都没装"],
			["claude", "Claude Code installed", "已装 Claude Code"],
			["all", "Claude Code and Codex", "Claude Code 和 Codex"],
			["cursor", "Cursor only", "只装 Cursor"],
		],
	});
	document.getElementById("settings-stage").innerHTML =
		`<figure>${settingsCard()}<figcaption>${L("Settings › Advanced › Command line. Hover or focus a status icon for its tooltip. Cursor reads Claude Code's and Codex's folders, so it shows installed through them and has no button.", "设置 › 高级 › 命令行。悬停或聚焦状态图标显示提示。Cursor 会读取 Claude Code 和 Codex 的文件夹，所以显示为通过它们安装，没有按钮。")}</figcaption></figure>`;
	document.getElementById("dot-row").innerHTML =
		`<figure>${titleBar(true)}<figcaption>${L("After updating from a version without it: a dot on Settings, once", "从没有这项功能的版本升级后：设置按钮上出现一个点，只出现一次")}</figcaption></figure><figure>${titleBar(false)}<figcaption>${L("Gone as soon as Settings › Advanced is opened. Never shown after a fresh install", "打开设置 › 高级后消失。全新安装不会出现")}</figcaption></figure>`;
};

const copy = () => {
	text("t-installer", "Installer option", "安装器选项");
	text(
		"l-installer",
		"One checkbox in Options. The installer only records the choice; FrameEver installs the skill the next time it starts.",
		"选项里多一个复选框。安装器只记录选择，帧刻下次启动时安装 skill。",
	);
	text("t-settings", "Settings", "设置");
	text(
		"l-settings",
		"AI agent rows sit under the frameever command row. Each row is the agent's name, a status icon with a tooltip, and Install or Remove.",
		"AI agent 行在 frameever 命令行下面。每行是 agent 名称、带提示的状态图标，以及安装或移除。",
	);
	text("t-dot", "Settings button dot", "设置按钮上的点");
	text(
		"l-dot",
		"A one-time pointer for upgraders. Nothing is installed for them.",
		"给升级用户的一次性提示。不会替他们安装任何东西。",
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
				["One copy per agent", "每个 agent 一份"],
				[
					"Claude Code: ~/.claude/skills. Codex: $CODEX_HOME/skills (default ~/.codex/skills). Cursor: ~/.cursor/skills. Cursor also reads the Claude Code and Codex folders, so when either holds a copy Cursor uses it and gets none of its own; installing for Claude Code or Codex removes a copy Cursor had of its own.",
					"Claude Code：~/.claude/skills。Codex：$CODEX_HOME/skills（默认 ~/.codex/skills）。Cursor：~/.cursor/skills。Cursor 也会读取 Claude Code 和 Codex 的文件夹，其中任何一个有副本时 Cursor 直接用它，自己不再放一份；给 Claude Code 或 Codex 安装时，会移除 Cursor 自己的那份。",
				],
			],
			[
				["Installer", "安装器"],
				[
					"Checked by default on a fresh install, never asked again on an update. Checked also turns PATH on. Records the choice in settings; the app installs the skill for the agents it finds (their folders exist) on its next start.",
					"全新安装默认勾选，更新时不再询问。勾选同时打开 PATH。选择记在设置里；应用下次启动时给找到的 agent（文件夹存在）安装 skill。",
				],
			],
			[
				["Install in Settings", "在设置里安装"],
				[
					"Installs the frameever command first when it is not on PATH (the same install as the frameever command row), then the skill.",
					"frameever 命令不在 PATH 时先装命令（和 frameever 命令那一行是同一个安装），再装 skill。",
				],
			],
			[
				["After an update", "更新之后"],
				[
					"On every start the app rewrites the copies it finds when they differ from the bundled skill. It never adds a copy that was not there.",
					"每次启动，应用发现副本和内置 skill 不同就重写。不会新增原来没有的副本。",
				],
			],
			[
				["Upgraders", "升级用户"],
				[
					"Nothing is installed. A dot on the Settings button shows once, until Settings › Advanced is opened.",
					"什么都不装。设置按钮上出现一个点，打开设置 › 高级后消失。",
				],
			],
			[
				["Uninstalling FrameEver", "卸载帧刻"],
				[
					"The uninstaller runs frameever agents remove, which deletes only SKILL.md files named frameever in the folders above. Other skills and files stay.",
					"卸载程序运行 frameever agents remove，只删除上述文件夹里名为 frameever 的 SKILL.md。其他 skill 和文件不动。",
				],
			],
			[
				["By hand", "手动"],
				[
					"frameever agents install --target claude|codex|cursor, frameever agents remove [--target ...]; --dry-run previews.",
					"frameever agents install --target claude|codex|cursor，frameever agents remove [--target ...]；--dry-run 只预览。",
				],
			],
		],
	);
	text("t-inv", "Where everything went", "功能位置");
	text(
		"l-inv",
		"Every agent entry point the CLI had before, and where it is now.",
		"CLI 以前给 agent 的每个入口，现在在哪。",
	);
	table(
		"inv-table",
		[
			["Before", "以前"],
			["Now", "现在"],
		],
		[
			[
				["frameever mcp serve and the MCP tools", "frameever mcp serve 和 MCP 工具"],
				["Removed. The skill and frameever guide --json replace it.", "已删除。由 skill 和 frameever guide --json 取代。"],
			],
			[
				["agents install --component skill|mcp|all", "agents install --component skill|mcp|all"],
				["agents install --target <agent>; --component is gone. agents remove is new.", "agents install --target <agent>，没有 --component。新增 agents remove。"],
			],
			[
				["frameever-demo skill", "frameever-demo skill"],
				["Removed.", "已删除。"],
			],
			[
				["Skill text about Cap, uploads and sharing", "skill 里关于 Cap、上传、分享的文字"],
				["Rewritten from this app's own commands; a test fails when it names a command or flag the CLI lacks.", "按本应用自己的命令重写；写了 CLI 没有的命令或参数，测试会失败。"],
			],
		],
	);
	text("t-ref", "References", "参考");
	text(
		"l-ref",
		"What the surface follows.",
		"这个界面参考了什么。",
	);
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
		s[key] = key === "agents" ? option.dataset.v === "true" : option.dataset.v;
		paint();
		return;
	}
	const toggle = event.target.closest("[data-toggle=agents]");
	if (toggle) {
		s.agents = !s.agents;
		paint();
	}
});

document.addEventListener("mouseover", (event) => {
	const line = event.target.closest("[data-tip]");
	const name = line ? line.dataset.tip : "";
	if (name !== s.tip && event.target.closest(".status")) {
		s.tip = name;
		paint();
	} else if (!event.target.closest(".status") && s.tip) {
		s.tip = "";
		paint();
	}
});

shell({
	here: "agents",
	depth: 1,
	sections: [
		["installer", "Installer option", "安装器选项"],
		["settings", "Settings", "设置"],
		["dot", "Settings button dot", "设置按钮上的点"],
		["rules", "Rules", "规则"],
		["inventory", "Where everything went", "功能位置"],
		["references", "References", "参考"],
	],
});
renderAll();
onChange(renderAll);
