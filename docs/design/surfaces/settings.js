const { L, icon, pick } = FE;

Object.assign(window.FRAMEEVER_ICONS, {
	captions:
		'<rect width="18" height="14" x="3" y="5" rx="2" ry="2"/><path d="M7 15h4M15 15h2M7 11h2M13 11h4"/>',
	workflow:
		'<rect width="8" height="8" x="3" y="3" rx="2"/><path d="M7 11v4a2 2 0 0 0 2 2h4"/><rect width="8" height="8" x="13" y="13" rx="2"/>',
	terminal:
		'<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>',
});

const v = {
	theme: "system",
	lang: "system",
	notify: true,
	launchAtLogin: false,
	mainStart: "close",
	afterDelete: "nothing",
	afterEditorClose: "show",
	afterCancel: "show",
	instantRes: "1080",
	studioQ: "balanced",
	fps: "60",
	instantFps: "60",
	bitrate: 53,
	countdown: "0",
	confirmMic: true,
	keepDrawings: true,
	cursor: true,
	keys: true,
	crash: true,
	autoStop: "0",
	clickHighlight: false,
	showInput: false,
	inputDevice: "auto",
	inputPreset: "wasd",
	inputPadPreset: "pad",
	inputSize: "60",
	inputOpacity: "80",
	inputPos: { x: 0, y: 1 },
	windowStyle: "region",
	focusCenter: false,
	windowAudio: false,
	isolation: "balanced",
	afterShot: "edit",
	afterStudio: "edit",
	afterInstant: "library",
	studioSound: true,
	autoZoom: false,
	zoom: 1.5,
	compress: false,
	keepCompressed: false,
	template: "FrameEver_{date:YYYY-MM-DD}_{time:HH-mm-ss}_{app}",
	downloads: "ask",
	channel: "stable",
	muxer: false,
	hotkeys: {
		shotArea: ["Ctrl", "Shift", "A"],
		shotWindow: [],
		shotDisplay: [],
		recArea: ["Ctrl", "Shift", "R"],
		recWindow: [],
		recDisplay: [],
		studio: [],
		instant: [],
		picker: [],
		cycle: [],
		cameraFocus: ["Ctrl", "Shift", "C"],
		stop: ["Ctrl", "Shift", "S"],
		pause: ["Ctrl", "Shift", "P"],
		restart: [],
	},
	terms: ["FrameEver", "HEVC", "帧刻"],
	excluded: [
		"FrameEver camera",
		"FrameEver recording controls",
		"FrameEver settings",
	],
};

const sections = [
	{
		id: "general",
		icon: "settings",
		en: "General",
		zh: "通用",
		sumEn: "Theme, language, notifications",
		sumZh: "主题、语言、通知",
		groups: [
			{
				en: "Appearance",
				zh: "外观",
				rows: [
					{
						k: "theme",
						en: "Theme",
						zh: "主题",
						c: "theme",
						was: ["General · Appearance", "通用 · 外观"],
						kit: "radio::RadioGroup + card body",
					},
					{
						k: "lang",
						en: "Language",
						zh: "界面语言",
						den: "The tray menu and window titles switch after a restart.",
						dzh: "托盘菜单和窗口标题在重启后切换。",
						c: "seg",
						opts: [
							["system", "System", "跟随系统"],
							["en", "English", "English"],
							["zh", "简体中文", "简体中文"],
						],
						was: ["General · Language", "通用 · 语言"],
						kit: "tab::TabBar segmented",
					},
				],
			},
			{
				en: "Startup",
				zh: "启动",
				rows: [
					{
						k: "launchAtLogin",
						en: "Open FrameEver at login",
						zh: "开机时启动帧刻",
						den: "Starts in the tray so shortcuts work right away.",
						dzh: "启动后待在托盘，快捷键随时可用。",
						c: "switch",
						was: ["Not in Cap", "Cap 里没有"],
						kit: "switch",
					},
				],
			},
			{
				en: "Notifications and sounds",
				zh: "通知和提示音",
				rows: [
					{
						k: "notify",
						en: "Notifications",
						zh: "系统通知",
						den: "Saved files, clipboard copies and finished compression.",
						dzh: "保存文件、复制到剪贴板、压缩完成时提醒。",
						c: "switch",
						was: ["General · App", "通用 · 应用"],
						kit: "switch",
					},
					{
						k: "recordingSounds",
						en: "Recording sounds",
						zh: "录制提示音",
						den: "Plays when a recording starts or stops and when you take a screenshot.",
						dzh: "开始录制、结束录制和截图时播放。",
						c: "switch",
						was: ["New in FrameEver", "FrameEver 新增"],
						kit: "switch",
					},
					{
						k: "chapterMarkSound",
						en: "Chapter mark sound",
						zh: "章节标记提示音",
						den: "Plays when you add a chapter mark while recording. Your microphone can pick it up.",
						dzh: "录制中添加章节标记时播放。麦克风可能会录进去。",
						c: "switch",
						was: ["Upstream · General · Recording", "上游 · 通用 · 录制"],
						kit: "switch",
					},
				],
			},
			{
				en: "Recording window",
				zh: "录制窗口",
				rows: [
					{
						k: "mainStart",
						en: "When recording starts",
						zh: "开始录制时",
						den: "What the main window does.",
						dzh: "主窗口如何处理。",
						c: "select",
						opts: [
							["close", "Close", "关闭"],
							["minimise", "Minimise", "最小化"],
						],
						was: ["General · Recording", "通用 · 录制"],
						kit: "select",
					},
					{
						k: "afterEditorClose",
						en: "When you close the editor",
						zh: "关闭编辑器时",
						den: "Applies once the last editor window closes.",
						dzh: "在最后一个编辑器窗口关闭后生效。",
						c: "select",
						opts: [
							["show", "Show the app", "显示应用"],
							["hidden", "Stay hidden", "保持隐藏"],
						],
						fresh: true,
						was: ["Upstream · Shortcuts", "上游 · 快捷键"],
						kit: "select",
					},
					{
						k: "afterCancel",
						en: "When you cancel",
						zh: "取消时",
						den: "Applies when you press Esc or close the picker.",
						dzh: "按 Esc 或关闭选择器时生效。",
						c: "select",
						opts: [
							["show", "Show the app", "显示应用"],
							["hidden", "Stay hidden", "保持隐藏"],
						],
						fresh: true,
						was: ["Upstream · Shortcuts", "上游 · 快捷键"],
						kit: "select",
					},
					{
						k: "afterDelete",
						en: "After deleting a recording",
						zh: "删除录制后",
						c: "select",
						opts: [
							["nothing", "Do nothing", "不做任何操作"],
							["reopen", "Reopen recorder", "重新打开录制窗口"],
						],
						was: ["General · Recording", "通用 · 录制"],
						kit: "select",
					},
				],
			},
		],
	},
	{
		id: "recording",
		icon: "video",
		cluster: true,
		en: "Recording",
		zh: "录制",
		sumEn: "What every recording shares",
		sumZh: "所有录制共用的设置",
		groups: [
			{
				en: "Before you record",
				zh: "开始之前",
				rows: [
					{
						k: "countdown",
						en: "Countdown",
						zh: "倒计时",
						c: "select",
						opts: [
							["0", "Off", "关闭"],
							["3", "3 seconds", "3 秒"],
							["5", "5 seconds", "5 秒"],
							["10", "10 seconds", "10 秒"],
						],
						was: ["General · Recording", "通用 · 录制"],
						kit: "select",
					},
					{
						k: "confirmMic",
						en: "Confirm without microphone",
						zh: "无麦克风时确认",
						den: "Ask first if no microphone is selected or available.",
						dzh: "未选麦克风或麦克风不可用时先询问。",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
				],
			},
			{
				en: "While recording",
				zh: "录制时",
				rows: [
					{
						k: "keepDrawings",
						en: "Keep drawings on screen",
						zh: "保留屏幕上的画笔内容",
						den: "When off, each drawing fades a few seconds after you draw it.",
						dzh: "关闭时，每一笔画完几秒后淡出。",
						c: "switch",
						was: ["New with Draw on screen", "随屏幕画笔新增"],
						kit: "switch",
						fresh: true,
					},
					{
						k: "autoStop",
						en: "Auto-stop",
						zh: "自动停止",
						c: "select",
						opts: [
							["0", "Off", "关闭"],
							["5", "5 minutes", "5 分钟"],
							["15", "15 minutes", "15 分钟"],
							["30", "30 minutes", "30 分钟"],
						],
						was: ["Recording options popover only", "只在录制选项弹层"],
						kit: "select",
					},
				],
			},
			{
				en: "Window recording",
				zh: "窗口录制",
				rows: [
					{
						k: "windowStyle",
						en: "Record a window as",
						zh: "窗口录制方式",
						c: "seg",
						opts: [
							["region", "Screen region", "屏幕区域"],
							["focused", "Focused window", "只录窗口"],
						],
						was: ["Picker options only", "只在选择器选项"],
						kit: "tab::TabBar segmented",
					},
					{
						k: "focusCenter",
						en: "Center the window on screen",
						zh: "把窗口移到屏幕中央",
						c: "switch",
						was: ["Picker options only", "只在选择器选项"],
						kit: "switch · waits for Focused window",
						dep: "windowStyle",
						depIs: "focused",
					},
					{
						k: "windowAudio",
						en: "App sound only",
						zh: "只录该程序的声音",
						c: "switch",
						was: ["New", "新增"],
						kit: "switch · Windows only",
					},
				],
			},
			{
				en: "Hidden from recordings",
				zh: "在录制中隐藏",
				rows: [
					{
						k: "excluded",
						en: "Excluded windows",
						zh: "排除的窗口",
						c: "excluded",
						stack: true,
						was: ["General · Excluded windows", "通用 · 排除的窗口"],
						kit: "setting + list + button",
					},
				],
			},
			{
				en: "Screenshots",
				zh: "截图",
				rows: [
					{
						k: "afterShot",
						en: "After a screenshot",
						zh: "截图后",
						c: "select",
						opts: [
							["edit", "Open editor", "打开编辑器"],
							["card", "Show card", "显示卡片"],
							["copy", "Copy", "复制"],
							["both", "Copy and edit", "复制并编辑"],
							["none", "Do nothing", "不做任何操作"],
						],
						was: ["Shortcuts · outcome panel", "快捷键 · 结果面板"],
						kit: "select",
					},
				],
			},
		],
	},
	{
		id: "studio",
		icon: "clapperboard",
		en: "Studio",
		zh: "工作室",
		sumEn: "Recordings you edit afterwards",
		sumZh: "录完再进编辑器的录制",
		groups: [
			{
				en: "Recording",
				zh: "录制",
				rows: [
					{
						k: "studioQ",
						en: "Studio quality",
						zh: "工作室画质",
						c: "tiers",
						opts: [
							[
								"balanced",
								"Balanced",
								"均衡",
								"Sharp at a sensible size. Recommended.",
								"清晰且大小适中，推荐。",
							],
							[
								"small",
								"Smaller files",
								"更小的文件",
								"Saves disk space; fine detail can soften.",
								"省空间，细节可能变软。",
							],
							[
								"max",
								"Maximum detail",
								"最高细节",
								"For heavy editing; uses the most space.",
								"适合大量后期，最占空间。",
							],
							[
								"custom",
								"Custom",
								"自定义",
								"Set the screen bitrate yourself.",
								"自己设定屏幕码率。",
							],
						],
						was: ["Recording quality", "录制画质"],
						kit: "radio::RadioGroup + card body; Custom adds slider::Slider (2–400 Mbps, log scale); one muted line for the resolution Studio records at, following the chosen display, the camera (Compatibility with a camera caps it at 1600 × 1000) and the quality",
						fresh: true,
					},
					{
						k: "fps",
						en: "Frame rate",
						zh: "帧率",
						info: [
							"Match display records at your display's refresh rate, up to 120 FPS. Above 60 FPS uses more CPU and disk space.",
							"跟随显示器按显示器的刷新率录制，最高 120 帧/秒。高于 60 帧/秒会多占 CPU 和磁盘空间。",
						],
						c: "select",
						opts: [
							["match", "Match display", "跟随显示器"],
							["24", "24 FPS", "24 帧/秒"],
							["25", "25 FPS", "25 帧/秒"],
							["30", "30 FPS", "30 帧/秒"],
							["60", "60 FPS (Recommended)", "60 帧/秒（推荐）"],
							["120", "120 FPS", "120 帧/秒"],
						],
						more: [
							["144", "144 FPS", "144 帧/秒"],
							["165", "165 FPS", "165 帧/秒"],
							["240", "240 FPS", "240 帧/秒"],
						],
						was: [
							"General · While recording (Maximum frame rate); now Studio only",
							"通用 · 录制时（最高帧率）；现在只管工作室录制",
						],
						kit: "select; 144, 165 and 240 FPS are macOS only, and join Windows only if a measurement shows steady delivery; on macOS the help drops \"up to 120 FPS\"",
						fresh: true,
					},
					{
						k: "cursor",
						en: "Separate cursor",
						zh: "单独捕获光标",
						den: "Adjust size and smoothing in the editor.",
						dzh: "可在编辑器调整大小和平滑度。",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
					{
						k: "keys",
						en: "Record input",
						zh: "记录操作输入",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
					{
						k: "crash",
						en: "Crash recovery",
						zh: "崩溃恢复",
						den: "Records in fragments, slightly larger while capturing.",
						dzh: "分段录制，录制期间文件略大。",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
				],
			},
			{
				en: "New projects",
				zh: "新项目",
				rows: [
					{
						k: "studioSound",
						en: "Studio Sound",
						zh: "录音棚音质",
						den: "Clean up microphone audio. Turn it off per project.",
						dzh: "自动清理麦克风音频，可按项目关闭。",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
					{
						k: "isolation",
						en: "Voice isolation",
						zh: "人声隔离",
						den: "What Studio Sound starts with in a new project.",
						dzh: "新项目里录音棚音质一开始用的强度。",
						c: "seg",
						opts: [
							["light", "Light", "轻度"],
							["balanced", "Balanced", "均衡"],
							["strong", "Strong", "强力"],
						],
						was: ["Editor audio tab only", "只在编辑器音频页"],
						kit: "tab::TabBar segmented",
						dep: "studioSound",
					},
					{
						k: "autoZoom",
						en: "Auto zoom on clicks",
						zh: "点击时自动缩放",
						den: "Adds zoom segments around mouse clicks.",
						dzh: "围绕鼠标点击添加缩放片段。",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
					{
						k: "zoom",
						en: "Zoom amount",
						zh: "缩放倍数",
						den: "Also used for zoom segments you add yourself.",
						dzh: "手动添加的缩放片段也用这个倍数。",
						c: "slider",
						was: ["General · Recording", "通用 · 录制"],
						kit: "slider::Slider",
					},
				],
			},
			{
				en: "When it's done",
				zh: "完成之后",
				rows: [
					{
						k: "afterStudio",
						en: "After a Studio recording",
						zh: "工作室录制后",
						c: "select",
						opts: [
							["edit", "Open editor", "打开编辑器"],
							["card", "Show card", "显示卡片"],
							["show", "Show FrameEver", "显示帧刻"],
							["none", "Do nothing", "不做任何操作"],
						],
						was: ["Shortcuts · outcome panel", "快捷键 · 结果面板"],
						kit: "select",
					},
				],
			},
		],
	},
	{
		id: "instant",
		icon: "zap",
		en: "Instant",
		zh: "即时",
		sumEn: "Recordings that are finished when you stop",
		sumZh: "停止就是成片的录制",
		groups: [
			{
				en: "Recording",
				zh: "录制",
				rows: [
					{
						k: "instantRes",
						en: "Instant resolution",
						zh: "即时录制分辨率",
						den: "The most Instant recordings are saved at.",
						dzh: "即时录制保存时的最高分辨率。",
						c: "seg",
						opts: [
							["720", "720p", "720p"],
							["1080", "1080p", "1080p"],
							["1440", "1440p", "1440p"],
							["2160", "4K", "4K"],
						],
						was: ["Recording quality", "录制画质"],
						kit: "tab::TabBar segmented",
					},
					{
						k: "instantFps",
						en: "Frame rate",
						zh: "帧率",
						info: [
							"Applies to Instant recordings. Match display records at your display's refresh rate, up to 120 FPS. Above 60 FPS uses more CPU and disk space.",
							"只用于即时录制。跟随显示器按显示器的刷新率录制，最高 120 帧/秒。高于 60 帧/秒会多占 CPU 和磁盘空间。",
						],
						c: "select",
						opts: [
							["match", "Match display", "跟随显示器"],
							["24", "24 FPS", "24 帧/秒"],
							["25", "25 FPS", "25 帧/秒"],
							["30", "30 FPS", "30 帧/秒"],
							["60", "60 FPS (Recommended)", "60 帧/秒（推荐）"],
							["120", "120 FPS", "120 帧/秒"],
						],
						was: [
							"General · While recording (Maximum frame rate); now its own setting, seeded from it",
							"通用 · 录制时（最高帧率）；现在是即时录制自己的设置，初值取自它",
						],
						kit: "select; up to 120 FPS on every platform (MAX_INSTANT_FPS)",
						fresh: true,
					},
				],
			},
			{
				en: "Drawn into the video",
				zh: "画进视频",
				rows: [
					{
						k: "clickHighlight",
						en: "Click highlight",
						zh: "点击高亮",
						c: "switch",
						was: ["Recording options popover only", "只在录制选项弹层"],
						kit: "switch",
					},
					{
						k: "showInput",
						en: "Show input",
						zh: "显示操作",
						den: "Draws your keys, mouse or gamepad into the video.",
						dzh: "把按键、鼠标或手柄操作画进视频。",
						c: "switch",
						was: ["Recording options popover only", "只在录制选项弹层"],
						kit: "switch",
					},
					{
						k: "inputDevice",
						en: "Input device",
						zh: "操作显示设备",
						den: "Automatic draws the one you are using.",
						dzh: "“自动”会画出你正在用的设备。",
						c: "seg",
						under: ["Xbox controller connected", "已连接 Xbox 手柄"],
						opts: [
							["auto", "Automatic", "自动"],
							["keys", "Keyboard and mouse", "键盘和鼠标"],
							["gamepad", "Gamepad", "手柄"],
						],
						was: [
							"The Gamepad entry of the preset list",
							"预设列表里的“手柄”一项",
						],
						kit: "tab::TabBar segmented · waits for Show input",
						dep: "showInput",
					},
					{
						k: "inputPreset",
						en: "Input preset",
						zh: "操作显示预设",
						den: "The keys drawn for keyboard and mouse.",
						dzh: "用键盘和鼠标时画出的按键。",
						c: "select",
						opts: [
							["wasd", "WASD + mouse", "WASD + 鼠标"],
							["full", "Full keyboard", "全键盘"],
						],
						was: ["Recording options popover only", "只在录制选项弹层"],
						kit: "select · waits for Show input",
						dep: "showInput",
					},
					{
						k: "inputPadPreset",
						en: "Gamepad preset",
						zh: "手柄预设",
						den: "The pad drawn for a gamepad.",
						dzh: "用手柄时画出的手柄。",
						c: "select",
						opts: [
							["pad", "Gamepad", "手柄"],
							["mine", "No triggers", "不带扳机"],
						],
						was: [
							"New: a gamepad preset made in the preset maker",
							"新增：在预设制作窗口里做的手柄预设",
						],
						kit: "select · waits for Show input",
						dep: "showInput",
					},
					{
						k: "inputSize",
						en: "Input display size",
						zh: "操作显示大小",
						c: "slider",
						range: [30, 120, 1, ""],
						was: [
							"Editor only, for Studio projects",
							"只在编辑器，只对工作室项目",
						],
						kit: "slider 30–120 · waits for Show input",
						dep: "showInput",
					},
					{
						k: "inputOpacity",
						en: "Input display opacity",
						zh: "操作显示不透明度",
						c: "slider",
						range: [20, 100, 1, "%"],
						was: [
							"Editor only, for Studio projects",
							"只在编辑器，只对工作室项目",
						],
						kit: "slider 20–100 %, starts at 80 · waits for Show input",
						dep: "showInput",
					},
					{
						k: "inputPos",
						en: "Input display position",
						zh: "操作显示位置",
						den: "Drag it anywhere. It snaps to the edges and the centre.",
						dzh: "可以拖到任意位置，靠近边缘和中心时会吸附。",
						c: "pad",
						was: [
							"Four corners, recording options popover only",
							"四个角，只在录制选项弹层",
						],
						kit: "position pad 200 × 112 · waits for Show input",
						dep: "showInput",
					},
				],
			},
			{
				en: "When it's done",
				zh: "完成之后",
				rows: [
					{
						k: "afterInstant",
						en: "After an Instant recording",
						zh: "即时录制后",
						c: "select",
						opts: [
							["library", "Show in library", "显示资源库"],
							["card", "Show card", "显示卡片"],
							["copy", "Copy file", "复制文件"],
							["none", "Do nothing", "不做任何操作"],
						],
						was: ["Shortcuts · outcome panel", "快捷键 · 结果面板"],
						kit: "select",
						fresh: true,
					},
					{
						k: "compress",
						en: "Compress Instant recordings",
						zh: "自动压缩即时录制",
						den: "Makes an HEVC copy about half the size. The original stays.",
						dzh: "生成约一半大小的 HEVC 副本，原版保留。",
						c: "switch",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
					{
						k: "keepCompressed",
						en: "Keep only the copy",
						zh: "只保留压缩版",
						den: "Deletes the original to save space.",
						dzh: "删除原版以节省空间。",
						c: "switch",
						dep: "compress",
						was: ["General · Recording", "通用 · 录制"],
						kit: "switch",
					},
				],
			},
		],
	},
	{
		id: "editing",
		icon: "pencil",
		cluster: true,
		en: "Editing",
		zh: "编辑",
		sumEn: "Captions, input presets",
		sumZh: "字幕、操作显示预设",
		groups: [
			{
				en: "Captions",
				zh: "字幕",
				rows: [
					{
						k: "terms",
						en: "Remembered terms",
						zh: "记住的词条",
						den: "Names and jargon Whisper should spell your way.",
						dzh: "让 Whisper 按你的写法拼写的名称和术语。",
						c: "terms",
						stack: true,
						was: ["Transcription", "转写"],
						kit: "input + tag",
					},
				],
			},
			{
				en: "Input display",
				zh: "操作显示",
				rows: [
					{
						k: "inputPresets",
						en: "Input presets",
						zh: "操作显示预设",
						den: "Layouts for the input display. Studio and Instant recordings share them.",
						dzh: "操作显示的键位布局，工作室和即时录制共用。",
						c: "presets",
						stack: true,
						was: [
							"Editor · Input display tab only",
							"只在编辑器的操作显示页签",
						],
						kit: "list + button",
					},
				],
			},
		],
	},
	{
		id: "storage",
		icon: "folder",
		en: "Storage",
		zh: "存储",
		sumEn: "Storage folder, names",
		sumZh: "存储文件夹、命名",
		groups: [
			{
				en: "Storage folder",
				zh: "存储文件夹",
				rows: [
					{
						k: "folder",
						en: "Storage folder",
						zh: "存储文件夹",
						c: "folder",
						stack: true,
						was: ["General · Storage", "通用 · 存储"],
						kit: "setting + button; native folder picker",
					},
				],
			},
			{
				en: "Default project name",
				zh: "默认项目名称",
				rows: [
					{
						k: "template",
						en: "Name template",
						zh: "名称模板",
						c: "template",
						stack: true,
						was: ["General · Default project name", "通用 · 默认项目名称"],
						kit: "input + tag",
					},
				],
			},
		],
	},
	{
		id: "shortcuts",
		icon: "keyboard",
		en: "Shortcuts",
		zh: "快捷键",
		sumEn: "Work from any app",
		sumZh: "在任何应用中可用",
		groups: [
			{
				en: "Screenshots",
				zh: "截图",
				rows: [
					{
						k: "shotArea",
						en: "Screenshot an area",
						zh: "截取区域",
						c: "hotkey",
					},
					{
						k: "shotWindow",
						en: "Screenshot a window",
						zh: "截取窗口",
						c: "hotkey",
					},
					{
						k: "shotDisplay",
						en: "Screenshot the display",
						zh: "截取显示器",
						c: "hotkey",
					},
				],
			},
			{
				en: "Start recording",
				zh: "开始录制",
				rows: [
					{
						k: "recArea",
						en: "Record an area",
						zh: "录制区域",
						c: "hotkey",
					},
					{
						k: "recWindow",
						en: "Record a window",
						zh: "录制窗口",
						c: "hotkey",
					},
					{
						k: "recDisplay",
						en: "Record a display",
						zh: "录制显示器",
						c: "hotkey",
					},
					{
						k: "studio",
						en: "Start Studio",
						zh: "开始工作室录制",
						c: "hotkey",
					},
					{
						k: "instant",
						en: "Start Instant",
						zh: "开始即时录制",
						c: "hotkey",
					},
					{
						k: "picker",
						en: "Open picker",
						zh: "打开录制选择器",
						c: "hotkey",
					},
					{
						k: "cycle",
						en: "Cycle mode",
						zh: "切换录制模式",
						c: "hotkey",
					},
					{
						k: "cameraFocus",
						en: "Focus camera preview",
						zh: "聚焦摄像头预览",
						c: "hotkey",
					},
				],
			},
			{
				en: "While recording",
				zh: "录制时",
				rows: [
					{
						k: "stop",
						en: "Stop",
						zh: "停止录制",
						c: "hotkey",
					},
					{
						k: "pause",
						en: "Pause or resume",
						zh: "暂停或继续",
						c: "hotkey",
					},
					{
						k: "restart",
						en: "Restart",
						zh: "重新开始",
						c: "hotkey",
					},
				],
			},
		],
		cluster: true,
	},
	{
		id: "automations",
		icon: "workflow",
		en: "Automations",
		zh: "自动化",
		sumEn: "2 rules, local only",
		sumZh: "2 条规则，仅在本机运行",
		groups: [
			{
				en: "Rules",
				zh: "规则",
				rows: [
					{
						k: "rules",
						en: "Rules",
						zh: "规则",
						c: "rules",
						bare: true,
						was: ["Automations", "自动化"],
						kit: "setting + collapsible + select + input",
					},
				],
			},
		],
	},
	{
		id: "advanced",
		icon: "sliders-horizontal",
		en: "Advanced",
		zh: "高级",
		sumEn: "CLI, diagnostics, logs",
		sumZh: "CLI、诊断、日志",
		groups: [
			{
				en: "Command line",
				zh: "命令行",
				rows: [
					{
						k: "cli",
						en: "frameever command",
						zh: "frameever 命令",
						den: "For terminals, scripts and AI agents.",
						dzh: "用于终端、脚本和 AI agent。",
						c: "cli",
						was: ["CLI", "CLI"],
						kit: "setting + button",
					},
				],
			},
			{
				en: "AI agent skill",
				zh: "AI agent skill",
				rows: [
					{
						k: "agents",
						en: "AI agents",
						zh: "AI agent",
						den: "Installs the FrameEver skill so agents can use frameever.",
						dzh: "安装 frameever skill，agent 就能使用 frameever。",
						c: "agents",
						stack: true,
						was: ["Not in Cap", "Cap 里没有"],
						kit: "setting + button",
					},
				],
			},
			{
				en: "Reliability",
				zh: "可靠性",
				rows: [
					{
						k: "muxer",
						en: "Out-of-process muxer",
						zh: "独立进程封装",
						den: "Writes video in a separate process so a crash loses less.",
						dzh: "在独立进程写入视频，崩溃时损失更少。",
						c: "switch",
						was: ["Experimental", "实验功能"],
						kit: "switch",
					},
				],
			},
			{
				en: "Troubleshooting",
				zh: "排查问题",
				rows: [
					{
						k: "diag",
						en: "Diagnostic report",
						zh: "诊断报告",
						den: "A short test that flashes and beeps. Stays on this PC.",
						dzh: "一次会闪烁和发声的短测试，报告只存在本机。",
						c: "button",
						label: ["Run test", "运行测试"],
						was: ["Feedback", "反馈"],
						kit: "setting + button",
					},
					{
						k: "logs",
						en: "Logs",
						zh: "日志",
						den: "Stay on this PC until you attach them yourself.",
						dzh: "只存在本机，由你决定是否附到问题报告。",
						c: "logs",
						was: ["Feedback", "反馈"],
						kit: "setting + button",
					},
				],
			},
		],
		cluster: true,
	},
	{
		id: "about",
		icon: "info",
		en: "About",
		zh: "关于",
		sumEn: "Version 1.2.0, updates, licences",
		sumZh: "版本 1.2.0、更新、许可",
		groups: [
			{
				en: "",
				zh: "",
				rows: [
					{
						k: "version",
						en: "Version",
						zh: "版本",
						c: "version",
						bare: true,
						was: ["Sidebar footer", "侧栏底部"],
						kit: "setting + button",
					},
				],
			},
			{
				en: "Updates",
				zh: "更新",
				rows: [
					{
						k: "downloads",
						en: "Update downloads",
						zh: "更新下载",
						den: "Choose whether FrameEver downloads updates automatically.",
						dzh: "选择 FrameEver 是否自动下载更新。",
						c: "seg",
						opts: [
							["auto", "Auto", "自动"],
							["ask", "Ask first", "先询问"],
							["never", "Never", "从不"],
						],
						was: ["General · Updates", "通用 · 更新"],
						kit: "tab::TabBar segmented",
					},
					{
						k: "channel",
						en: "Update channel",
						zh: "更新通道",
						den: "Nightly builds come first and may be unstable.",
						dzh: "预览版抢先发布，可能不稳定。",
						c: "seg",
						opts: [
							["stable", "Stable", "正式版"],
							["nightly", "Nightly", "预览版"],
						],
						was: ["General · Updates", "通用 · 更新"],
						kit: "tab::TabBar segmented",
					},
					{
						k: "report",
						en: "Report a problem",
						zh: "报告问题",
						den: "Opens GitHub in your browser. Nothing is sent until you submit.",
						dzh: "在浏览器打开 GitHub，提交前不发送任何内容。",
						c: "button",
						label: ["Open GitHub", "打开 GitHub"],
						was: ["Feedback", "反馈"],
						kit: "setting + button",
					},
				],
			},
			{
				en: "What's new",
				zh: "更新日志",
				rows: [
					{
						k: "log",
						en: "Changelog",
						zh: "更新日志",
						c: "changelog",
						bare: true,
						was: ["Changelog", "更新日志"],
						kit: "collapsible",
					},
				],
			},
			{
				en: "Licences",
				zh: "许可",
				rows: [
					{
						k: "credits",
						en: "Licences",
						zh: "许可",
						c: "credits",
						stack: true,
						was: ["Sidebar footer", "侧栏底部"],
						kit: "setting",
					},
				],
			},
		],
	},
];

const ui = {
	drawn: new Set(),
	page: "general",
	search: "",
	popup: null,
	listening: null,
	conflict: null,
	needMod: false,
	ruleOpen: 0,
	flash: null,
	stateTab: "update",
	updateState: "ready",
	logOpen: new Set(["1.2.0"]),
	logMore: new Set(),
	logOlder: false,
};
const drawOnce = (name, width) => {
	const still = ui.drawn.has(name);
	ui.drawn.add(name);
	return FE.doodle(name, { width, still });
};
const rowOf = (key) => {
	for (const section of sections) {
		for (const group of section.groups) {
			const row = group.rows.find((candidate) => candidate.k === key);
			if (row) return { section, group, row };
		}
	}
	return null;
};
const allRows = () =>
	sections.flatMap((section) =>
		section.groups.flatMap((group) =>
			group.rows.map((row) => ({ section, group, row })),
		),
	);
const hotkeyText = (keys) =>
	keys.map((key) => `<span class="kbd">${key}</span>`).join("");
const seg = (k, opts) =>
	`<div class="seg">${opts.map(([value, en, zh]) => `<button class="${v[k] === value ? "on" : ""}" data-pick="${k}:${value}">${L(en, zh)}</button>`).join("")}</div>`;
const miniColors = {
	system: ["var(--neutral-3)", "#F4F5F9"],
	light: ["#E6E8F0", "#F8F9FC"],
	dark: ["#1B1F2E", "#10131E"],
};

const LOG_INSTALLED = "1.2.0";

const LOG_HIGHLIGHTS = [
	{
		"icon": "columns-2",
		"en": [
			"Comparison track",
			"Two clips at once, side by side, stacked or wiped"
		],
		"zh": [
			"对比轨",
			"两段视频同屏，左右、上下、画中画或擦除"
		]
	},
	{
		"icon": "square-dashed",
		"en": [
			"Blank projects",
			"Start without a recording and try 8 Looks on hover"
		],
		"zh": [
			"空白项目",
			"不录制也能新建，8 个风格悬停试看"
		]
	},
	{
		"icon": "keyboard",
		"en": [
			"Keycaps and sounds",
			"3D keycaps, with sounds for keys and clicks"
		],
		"zh": [
			"键帽与音效",
			"三维键帽，按键和点击带六套音色"
		]
	},
	{
		"icon": "mouse-pointer-2",
		"en": [
			"Cursor and zoom",
			"A spring trail on the cursor; auto zoom follows it"
		],
		"zh": [
			"光标与缩放",
			"光标带弹簧拖尾，自动缩放跟着光标走"
		]
	},
	{
		"icon": "workflow",
		"en": [
			"AI agents",
			"One click adds the skill so agents record and export"
		],
		"zh": [
			"AI agent",
			"一键装上 skill，agent 直接录制和导出"
		]
	}
];

const LOG = [
	{
		"v": "1.2.0",
		"date": "2026-12-09",
		"head": [
			"Compare two clips on one timeline, start from a blank project, and let your agent drive FrameEver from the command line.",
			"对比轨能在主轨下方同时播放第二个片段，空白项目和风格让剪辑不必从录制开始，按键显示成三维键帽并带声音，光标和自动缩放更顺，AI agent 能直接用帧刻的命令行；录制更稳，卡住的停止和丢失的显卡会说清楚。"
		],
		"groups": [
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
					"不再带有 Cap 云端功能留下的代码和名字；旧版本写下的项目、规则和报告照常读取"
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
		]
	},
	{
		"v": "1.1.6",
		"date": "2026-12-01",
		"head": [
			null,
			"录制区域可以跨多块显示器；即时录制能直接进编辑器剪辑；资源库有了滚动条，压缩过的录制一眼看得出来。"
		],
		"groups": [
			[
				[
					"New",
					"新增"
				],
				[
					"Windows 上录制区域和截图区域可以跨多块显示器：从一块屏拖到另一块屏框选，录制时把几块屏拼成一个画面",
					"即时录制可以“在编辑器中剪辑”：复制成同名的工作室项目并打开编辑器，原录制保持不变",
					"资源库右侧有了可拖动的滚动条，点轨道直接跳到对应位置"
				]
			],
			[
				[
					"Improved",
					"改进"
				],
				[
					"框选打开时放着这块屏上次框的区域，可以直接用，也可以重画；锁定仍表示固定不动",
					"编辑器导出的视频、GIF 和音频默认直接存进存储文件夹的 Exports，要换位置点导出按钮旁的“另存为…”",
					"播放压缩版的录制在卡片和列表上标出“已压缩 −75%”，删掉原版后也能看到省了多少；“已导出”的勾悬停有提示",
					"录制条的计时区不再空出一大块，“重新开始录制？”这类确认弹窗更矮"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"录制条上方弹出提示时，录制条被挤离原位置",
					"操作显示里鼠标两个侧键的上下位置画反了",
					"快速点一下或触控板轻点框选后，选区跟着鼠标跑",
					"结果卡片会对只剩压缩版的录制再提供压缩",
					"命令行：压缩时删掉原版，报告的节省空间是 0"
				]
			]
		]
	},
	{
		"v": "1.1.5",
		"date": "2026-11-29",
		"head": [
			null,
			"Studio 录制可以选到 120 帧/秒、自定义码率；Windows 上停止录制更稳，结尾不再丢帧，保存久了也不会卡住应用；更新提示不再弹出会被挡住的对话框。"
		],
		"groups": [
			[
				[
					"New",
					"新增"
				],
				[
					"Studio 录制帧率最高 120 帧/秒（macOS 240），还能“跟随显示器”；即时录制有自己的帧率设置",
					"工作室画质加“自定义”，用滑块设定屏幕码率，下方写出这台显示器实际的录制尺寸",
					"更新提示改成标题栏标签、托盘和更新面板，可以跳过某个版本或稍后提醒",
					"录制和截图默认命名为 FrameEver_日期_时间，录窗口时带上程序名；长文件名中间省略，悬停看全名",
					"读屏软件和 Windows UI Automation 能按名字找到并按下应用里的按钮、标签页和开关",
					"命令行：`frameever record` 新增 `--video-bitrate`，停止时报告写入和丢失的帧数；磁盘快满时先预警，再自行停止并保存"
				]
			],
			[
				[
					"Improved",
					"改进"
				],
				[
					"Windows 上 Studio 录制停止后如果还在保存，应用照常可用：资源库卡片显示“正在保存…”，保存完成前不能删除、打开或导出这个项目，保存不会无限等下去",
					"停止之后采集到的画面和声音不再混进录制"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"Windows 上录制结尾少几帧（屏幕和摄像头都有）",
					"Windows 上即时录制收尾超过 10 秒时停止报失败",
					"剪辑之间有转场时导出提前结束",
					"字幕已转写但没开时，字幕面板一键“显示字幕”，不用重新生成",
					"没有光标形状时按键文件没有写出",
					"导出面板“透明 MOV”的提示文字撑出卡片",
					"命令行：`frameever record stop` 不再中途结束正在保存的后台录制；在 Windows 上等到超时后会结束卡住的录制进程，项目留给恢复"
				]
			]
		]
	},
	{
		"v": "1.1.4",
		"date": "2026-11-28",
		"head": [
			null,
			"压缩重新做了一遍：自动和手动压缩不再互相打架，进度在资源库、结果卡片和托盘上都看得到，还能取消；摄像头工具条的图标又能看见了。"
		],
		"groups": [
			[
				[
					"New",
					"新增"
				],
				[
					"压缩进度处处可见：资源库卡片和列表、工具栏（点开是队列，每项都能取消）、详情栏（带剩余时间）、Instant 录制后的结果卡片、托盘菜单和图标",
					"更多压缩入口：结果卡片上的“压缩”按钮、命令面板“压缩所选”、文件夹和智能文件夹右键“全部压缩”、命令行 `frameever compress`",
					"开始录制时压缩自动暂停，录完继续",
					"资源库详情栏的导出（包括转出的 GIF）可以直接用默认应用打开，或删除文件；删除进回收站，可以撤销"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"开了录制后自动压缩时，压缩中再点“压缩”会把录制的版本弄坏，之后切换版本一直报“文件被占用”，甚至可能丢掉原版",
					"切换原版和压缩版后，详情栏还停在旧的选择上",
					"摄像头气泡上方的工具条一片白、看不到图标；提词器、编辑器片段和截图图层的几个按钮图标也一样"
				]
			]
		]
	},
	{
		"v": "1.1.3",
		"date": "2026-11-26",
		"head": [
			null,
			"整屏预览的控制条只在鼠标到屏幕底部时出现；资源库网格在选中时不再跳动，详情栏改由按钮收起；默认词条换成我们自己的。"
		],
		"groups": [
			[
				[
					"Improved",
					"改进"
				],
				[
					"整屏预览：控制条默认隐藏，鼠标移到屏幕底部才出现，移开就收起，不再因为鼠标一动或按键就盖住画面"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"资源库：选中和取消选中时网格不再跳动。右侧详情栏不再跟着选中自动出现和消失，改由工具栏最右边的按钮显示或收起，并记住你的选择",
					"设置里“记住的词条”的默认内容改为 FrameEver 和帧刻；从旧版本带来、没有改过的示例词条（Cap、TypeScript、My Brand Name、mywebsite.com）会换成新的默认"
				]
			]
		]
	},
	{
		"v": "1.1.2",
		"date": "2026-11-25",
		"head": [
			null,
			"资源库预览的画面不再被控制条挡住；在接管鼠标的游戏里，点击高亮和点击效果也能正常工作。"
		],
		"groups": [
			[
				[
					"Improved",
					"改进"
				],
				[
					"资源库大预览：在窗口里画面放在顶栏和控制条之间，任何东西都不会盖在画面上；上一项、下一项按钮移到顶栏",
					"整屏预览时，鼠标停下后控制条在暂停时也会隐藏，暂停的那一帧可以完整看到",
					"鼠标点击的时间按事件发生的时刻记录，比原来更准"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"即时录制的点击高亮：在接管鼠标的游戏里点击现在会闪",
					"工作室录制：在接管鼠标的游戏里的点击现在会被记录，编辑器里的点击效果能用"
				]
			]
		]
	},
	{
		"v": "1.1.1",
		"date": "2026-11-25",
		"head": [
			null,
			"资源库预览可以逐帧看、拖动看和循环播放；主窗口更清爽；操作显示的预设可以带自己的大小、不透明度和手柄类型。"
		],
		"groups": [
			[
				[
					"New",
					"新增"
				],
				[
					"操作显示预设自带大小和不透明度：在预设制作窗口里用两个滑块调，保存在预设里，和项目或设置里的大小、不透明度相乘",
					"手柄预设可以指定手柄类型（Xbox、PlayStation、Switch），或者保持自动，跟随实际用的手柄"
				]
			],
			[
				[
					"Improved",
					"改进"
				],
				[
					"预设制作窗口：下方的空白换成属性栏，左边是大小和不透明度，右边是选中的按键、鼠标或手柄部件；右侧预览按它在视频里占的比例和不透明度画在左下角",
					"主窗口底部的录制选项改成图标按钮：悬停显示当前画质、帧率和倒计时，点击打开录制选项；即时模式下点击高亮和显示操作开着时，旁边各有一个小图标",
					"资源库大预览按专业播放器重做：← → 逐帧，在画面上按住左键左右拖动逐帧预览，空格或单击播放暂停，双击整屏，中键或按住空格拖动来移动放大的画面；PageUp、PageDown 切换上一项、下一项",
					"预览的时间旁边显示帧号；视频默认铺满窗口不裁切，截图默认原始大小，按 Z 切换；默认循环播放，按 R 或点循环按钮关闭",
					"预览的控制条浮在画面上，播放时鼠标不动会自动隐藏；新增音量条；顶栏的导出、用默认应用打开、在文件夹中显示改成图标"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"操作显示：在独占鼠标的游戏里长按鼠标键（例如按住右键转镜头）现在能显示",
					"倒计时期间可以点击下面的界面，倒计时不再挡住鼠标",
					"预设制作窗口里，手柄的图不再画到面板外面"
				]
			]
		]
	},
	{
		"v": "1.1.0",
		"date": "2026-11-25",
		"head": [
			null,
			"纯音频录制、资源库文件夹、录制后的结果卡片和分轨导出；字幕和缩放更好用，录制更稳。"
		],
		"groups": [
			[
				[
					"New",
					"新增"
				],
				[
					"纯音频录制：录制目标里选“音频”，导出 MP3 或 WAV；也可以导入音频文件。仅音频项目在编辑器里有柱状、波形、圆环三种可视化，能导出成带画面的视频",
					"资源库侧栏：文件夹、置顶和智能文件夹（按条件自动收集）。置顶的条目在“全部”里排在最前；项目改名或移动后仍在原来的文件夹里。窗口窄时侧栏自动收起，Ctrl+\\ 显示或隐藏",
					"资源库卡片按内容画：音频画波形，有字幕的显示第一句",
					"录制或截图结束后弹出结果卡片，可直接导出、复制或打开",
					"分轨导出：按剪辑后的时间线分别导出屏幕、摄像头和音频轨道，命令行用 `frameever export --tracks`",
					"摄像头图片：没有摄像头时用一张图片代替，画在摄像头的位置；编辑器里也可以给已有录制添加",
					"录制中可以切换麦克风和摄像头，工作室录制换摄像头不切段；切换失败时接回原来的设备继续录",
					"字幕：在转写里双击改词，在播放头处添加字幕，下载为 SRT 或 WebVTT",
					"增强画质：导出和暂停预览可选，预览工具栏可按住对比",
					"新录制第一次打开时自动生成缩放，缩放更紧凑、更早开始，光标在点击和悬停处对准指针",
					"操作显示：可选设备、调大小和不透明度、放到任意位置；预设可在设置里新建、导入、编辑、改名，预设制作窗口带实时预览，也能做手柄预设",
					"屏幕画笔加入淡出开关、Shift 约束和矩形",
					"区域选择吸附常用比例",
					"应用内运行自动化规则",
					"编辑器关闭时把没用到的录制媒体移入回收站",
					"快捷键冲突时先询问再挪动；新增“以所选模式开始录制”快捷键",
					"诊断测试可选 20、40 或 60 秒"
				]
			],
			[
				[
					"Improved",
					"改进"
				],
				[
					"主窗口：显示器、窗口、区域是三个大按钮，摄像头和音频在旁边叠成两个小按钮；截图按钮移到标题栏，选了摄像头或音频时也能用；“开始录制”占满整行",
					"设置窗口分为十页，工作室和即时录制各占一页，从属选项只在开关打开后出现",
					"资源库第一次打开为 1440 × 860，屏幕小时缩到放得下；网格按素材比例排满，预览不再裁掉画面",
					"资源库大预览默认按原始大小显示，比窗口大时才缩小；滚轮以指针处缩放，放大后可拖动",
					"新的导出默认 1080p60，不超过源尺寸，帧率取录制时的帧率",
					"缩小画面的采样更清晰，编辑器预览更省资源",
					"MP4 导出可以边下载边播放",
					"字幕模型改从帧刻自己的地址下载，慢速和不稳定的网络上也能下完"
				]
			],
			[
				[
					"Fixed",
					"修复"
				],
				[
					"拔掉麦克风后录制继续，并重试该设备",
					"没有屏幕帧的片段被略过，不再让整段录制失败",
					"迟到的音频不再推迟片段的画面起点",
					"只录窗口时光标跟随窗口移动",
					"编辑器里删除录制不再报拒绝访问",
					"帧刻卡死时重新打开能结束旧进程，启动失败不再无声退出",
					"读不出的项目配置在被覆盖前先留一份副本",
					"命令行导出成功后不再在退出时崩溃，与帧刻同时改同一个项目时互相等待",
					"改名、导入长文件名、片段编号、截图编辑器快捷键等一批小问题"
				]
			]
		]
	},
	{
		"v": "1.0.0",
		"date": "2026-11-19",
		"head": [
			null,
			"全新的原生界面版本，改名为 FrameEver · 帧刻。2.x 和官方 Cap 的录制、截图和设置用单独下载的 FrameEver Converter 转进来。"
		],
		"groups": [
			[
				[
					"全新的应用",
					"全新的应用"
				],
				[
					"原生界面：不再基于网页技术，用 Rust 和 GPUI 直接在 GPU 上绘制",
					"新配色 Klein Field：深浅两套主题，克莱因蓝只用在主操作、开启的控件、焦点、链接和进度上，没有渐变和阴影",
					"新图标、安装界面和引导：引导介绍两种录制模式、资源库和快捷键，可以随时再看一遍",
					"简体中文和英文界面，在 设置 → 通用 里切换；字体为 Inter 和 HarmonyOS Sans",
					"遵循 Windows 的“动画效果”设置，关闭后界面不再移动",
					"macOS（Apple 芯片）安装包随版本提供，由 CI 编译和测试，还没在真机上验证"
				]
			],
			[
				[
					"录制",
					"录制"
				],
				[
					"录制模式只有工作室和即时两种；截图是“开始录制”旁边的独立按钮，托盘里有自己的子菜单",
					"录制窗口是只管录制的小窗口；按 Ctrl+L 或点“资源库”，资源库开成自己的窗口，两个窗口可以同时开着、各关各的，资源库也能被录下来",
					"开始前可设录制选项；录制中可换摄像头和麦克风、隐藏控制条",
					"录制时可以在屏幕上画",
					"可设定时自动停止，倒计时可跳过",
					"工作室录制可加章节标记，录制条上有按钮，编辑器的时间轴上能看到和修改",
					"断电、崩溃或被中断的工作室录制，打开时会先恢复，保住已经录下的部分",
					"录制时不让 Windows 进入睡眠",
					"开始录制、结束录制和截图的提示音可以在设置里关掉",
					"即时录制有点击高亮、静音和按住说话快捷键",
					"区域选择器重做：控制条贴在选区旁，全部可用键盘操作，截图时带放大镜",
					"摄像头气泡有固定的工具条，可用键盘移动",
					"提词器分阅读和编辑两个视图",
					"托盘菜单重做；录制时只有左键点托盘图标才会停止"
				]
			],
			[
				[
					"编辑与导出",
					"编辑与导出"
				],
				[
					"编辑器重新布局：预览和检查器在上，时间轴全宽在下，导出是单独一页",
					"时间轴：Q/W 删除播放头前后的部分，片段可复制粘贴，方向键逐帧，Home/End 跳到两端，过渡处有标记",
					"过渡：把一个片段拖到另一个上面，重叠的部分就是过渡；新增十种过渡，点过渡上的标记可以更换，拖两边可改长短",
					"转写：在文字里选中词语就能剪掉或恢复对应的画面，可查找；“清理”能找出语气词和停顿，逐个勾选后一次剪掉",
					"字幕可选是否显示语气词；推荐的字幕模型换成 Parakeet v2",
					"人声 EQ：六个预设，可拖动曲线上的五个点，带去口水音，按片段设置或应用到全部",
					"形状轨道：箭头、直线、矩形、椭圆、高亮和序号六种形状，在预览上直接画，在时间轴上有自己的轨道",
					"样式预设：文字、遮罩、字幕和形状的外观可以存下来再用",
					"预览速度：播放控制旁可切换预览的播放速度，不影响导出",
					"全屏预览（F），可把当前帧导出为图片",
					"导出支持 HEVC 和 AV1，同样画质下文件约为 H.264 的 1/3 到 1/4",
					"每次导出都记在项目里，保存对话框从上次的导出文件夹打开",
					"可以只导出一个片段：在片段菜单里选“导出这个片段…”，或选中片段再按“导出”，在导出页的“范围”里选它；MP4 和 GIF 都能用"
				]
			],
			[
				[
					"截图",
					"截图"
				],
				[
					"截图编辑器与视频编辑器同一套布局：背景、画面、图层三页",
					"新标注：序号、直线、荧光笔、对话气泡、聚光灯、放大镜",
					"可加入图片，可裁掉中间一条"
				]
			],
			[
				[
					"资源库",
					"资源库"
				],
				[
					"工作室录制、即时录制和截图在同一个网格里，按日期分组，可筛选、搜索、排序，缩略图大小可调",
					"列表视图；选择方式和文件资源管理器一样，右键有菜单",
					"详情面板：预览播放、重命名（F2）、信息、版本和导出记录",
					"按 Space 预览任何项目，可整屏；在视频卡片上悬停左右移动可拖看内容",
					"删除进回收站，8 秒内可撤销（Ctrl+Z），导出文件不动",
					"选中多项时可批量压缩、复制文件、在文件夹中显示和删除；压缩逐个排队",
					"即时录制可自动压缩为 HEVC，原版和压缩版随时切换或删除",
					"即时录制可以存为 GIF：在详情或右键菜单里选“存为 GIF”，拖两个把手选一段，选大、中、小三种尺寸，保存前能看到预估大小；GIF 记在这条录制的导出里",
					"可把文件直接拖到其他应用",
					"在资源管理器里增删文件，资源库自动更新"
				]
			],
			[
				[
					"其他",
					"其他"
				],
				[
					"命令面板（Ctrl+K）：搜索并执行命令",
					"设置窗口重做，可搜索，全部可用键盘操作",
					"存储文件夹：项目、截图和导出都在 `视频\\FrameEver` 里，可在设置里更改；项目是 `.ever` 文件夹",
					"更新下载可选自动、先询问（默认）或从不",
					"即时录制结束后可选在资源库中显示、复制文件或不做任何操作",
					"项目名模板支持 `{random}` 和 `{random:N}`",
					"命令行工具 `frameever`（设置 → CLI 安装），供脚本和 AI 智能体调用",
					"FrameEver Converter：单独下载的小程序，找到 Cap-aniBullet 2.x 和官方 Cap 的数据，先预览再转换",
					"应用异常退出时留下崩溃记录，随导出的日志一起带上"
				]
			]
		]
	}
];

const logCode = (text) =>
	text
		.replaceAll("&", "&amp;")
		.replaceAll("<", "&lt;")
		.replace(/`([^`]+)`/g, "<code>$1</code>");
const logDate = (date) => {
	const [y, m, d] = date.split("-").map(Number);
	const month = [
		"Jan",
		"Feb",
		"Mar",
		"Apr",
		"May",
		"Jun",
		"Jul",
		"Aug",
		"Sep",
		"Oct",
		"Nov",
		"Dec",
	][m - 1];
	return L(`${d} ${month} ${y}`, date);
};
const LOG_SHOWN = 3;
const LOG_FIRST = 4;
const logTiles = () =>
	`<div class="log-hl">${LOG_HIGHLIGHTS.map(
		(h, i) =>
			`<button class="log-tile" data-whatsnew="${i}" title="${pick(h.en[1], h.zh[1])}"><span class="log-still"><iframe title="" tabindex="-1" loading="eager" src="whats-new-media.html#scene=${i + 1}&t=0"></iframe></span><span class="log-name">${L(h.en[0], h.zh[0])}</span></button>`,
	).join("")}</div><div class="log-acts"><button class="btn" data-whatsnew="0">${icon("wand-sparkles", "sm")}${L("Open What's new", "打开新内容")}</button></div>`;
const logGroup = (entry, [[en, zh], items]) => {
	const key = `${entry.v}:${zh}`;
	const all = ui.logMore.has(key);
	const shown = all ? items : items.slice(0, LOG_SHOWN);
	const rest = items.length - shown.length;
	return `<div class="log-group"><h5>${L(en, zh)}<small class="tnum">${items.length}</small></h5><ul>${shown.map((item) => `<li>${logCode(item)}</li>`).join("")}</ul>${rest > 0 ? `<button class="log-more" data-logmore="${key}">${L(`Show ${rest} more`, `再显示 ${rest} 条`)}${icon("chevron-down", "sm")}</button>` : all && items.length > LOG_SHOWN ? `<button class="log-more open" data-logmore="${key}">${L("Show fewer", "收起")}${icon("chevron-down", "sm")}</button>` : ""}</div>`;
};
const logEntry = (entry, index, last) => {
	const open = ui.logOpen.has(entry.v);
	const installed = entry.v === LOG_INSTALLED;
	const head = L(entry.head[0] ?? entry.head[1], entry.head[1]);
	const dot = installed
		? `<span class="log-dot on">${icon("check", "sm")}</span>`
		: `<span class="log-dot"></span>`;
	const mark = installed
		? `<span class="log-inst" tabindex="0" aria-label="${pick("Installed", "已安装")}">${icon("circle-check", "sm")}<span class="tooltip" role="tooltip">${L("Installed", "已安装")}</span></span>`
		: "";
	const body = open
		? `${entry.v === LOG_INSTALLED ? logTiles() : ""}${entry.groups.map((group) => logGroup(entry, group)).join("")}`
		: "";
	return `<div class="log-ver ${last ? "last" : ""} ${open ? "open" : ""}">${dot}<button class="log-head" data-log="${entry.v}" aria-expanded="${open}"><b class="tnum">${entry.v}</b><span class="log-date tnum">${logDate(entry.date)}</span>${mark}<span class="grow"></span>${icon("chevron-down", "sm")}</button><p class="log-sum">${head}</p>${body}</div>`;
};

const controls = {
	switch: (row) =>
		`<div class="row-control"><button class="switch ${v[row.k] ? "on" : ""}" data-toggle="${row.k}" role="switch" aria-checked="${v[row.k]}" aria-label="${pick(row.en, row.zh)}" style="border:0;cursor:pointer"></button></div>`,
	seg: (row) =>
		row.under
			? `<div class="row-control" style="flex-direction:column;align-items:flex-end;gap:4px">${seg(row.k, row.opts)}<div class="hint">${L(...row.under)}</div></div>`
			: `<div class="row-control">${seg(row.k, row.opts)}</div>`,
	select: (row) => {
		const current = [...row.opts, ...(row.more ?? [])].find(
			([value]) => value === v[row.k],
		);
		const open = ui.popup === row.k;
		const item = ([value, en, zh]) =>
			`<button data-pick="${row.k}:${value}">${L(en, zh)}${value === v[row.k] ? icon("check") : ""}</button>`;
		const more = row.more
			? `<hr><div class="menu-note">${L("macOS; Windows if measured steady", "macOS；Windows 实测稳定才有")}</div>${row.more.map(item).join("")}`
			: "";
		const menu = open
			? `<div class="menu pop" style="top:34px;right:0">${row.opts.map(item).join("")}${more}</div>`
			: "";
		return `<div class="row-control" style="position:relative"><button class="pick-select" data-popup="${row.k}"><span>${L(current[1], current[2])}</span>${icon("chevron-down")}</button>${menu}</div>`;
	},
	theme: () =>
		`<div class="row-control"><div class="themes">${[
			["system", "System", "跟随系统"],
			["light", "Light", "浅色"],
			["dark", "Dark", "深色"],
		]
			.map(
				([value, en, zh]) =>
					`<button class="theme-card ${v.theme === value ? "on" : ""}" data-pick="theme:${value}"><span class="theme-mini"><i style="background:${miniColors[value][0]}"></i><i style="background:${miniColors[value][1]}"></i></span>${L(en, zh)}</button>`,
			)
			.join("")}</div></div>`,
	tiers: (row) =>
		`<div class="tiers">${row.opts.map(([value, en, zh, den, dzh]) => `<button class="tier ${v[row.k] === value ? "on" : ""}" data-pick="${row.k}:${value}"><b>${L(en, zh)}</b><small>${L(den, dzh)}</small></button>`).join("")}</div>${row.k === "studioQ" ? studioQualityExtras() : ""}`,
	slider: (row) => {
		const [min, max, step, unit] = row.range ?? [1, 4, 0.1, "x"];
		return `<div class="row-control"><input type="range" min="${min}" max="${max}" step="${step}" value="${v[row.k]}" data-range="${row.k}" data-unit="${unit}" data-digits="${step < 1 ? 1 : 0}" aria-label="${pick(row.en, row.zh)}" style="width:160px;accent-color:var(--primary)"><span class="tnum hint" style="width:32px">${Number(v[row.k]).toFixed(step < 1 ? 1 : 0)}${unit}</span></div>`;
	},
	pad: (row) =>
		`<div class="row-control"><div class="pos-pad" data-pad="${row.k}" role="group" tabindex="0" aria-label="${pick(row.en, row.zh)}"><i class="pos-knob" style="left:${v[row.k].x * 100}%;top:${v[row.k].y * 100}%"></i></div></div>`,
	button: (row) =>
		`<div class="row-control"><button class="btn">${L(...row.label)}</button></div>`,
	logs: () =>
		`<div class="row-control"><button class="btn">${L("Export logs", "导出日志")}</button><button class="btn ghost">${L("Open folder", "打开文件夹")}</button></div>`,
	cli: () =>
		`<div class="row-control"><span class="badge pass">${L("On PATH", "已在 PATH")}</span><button class="btn ghost">${L("Uninstall", "卸载")}</button></div>`,
	agents: () =>
		`<div class="chips" style="flex-direction:column;align-items:stretch;gap:8px">${[
			[L("Common folder", "通用目录"), "~/.agents/skills", "Codex · Cursor  +13", true],
			["Claude Code", "~/.claude/skills", "Claude Code · Cursor  +3", false],
			["Antigravity", "~/.gemini/config/skills", "Antigravity", false],
		]
			.map(
				([name, path, readers, on]) =>
					`<div class="preset-line" style="align-items:flex-start"><span class="grow" style="display:flex;flex-direction:column;gap:2px">${name}<span class="hint">${path}</span><span class="hint">${readers}</span></span><span class="hint" title="${on ? pick("Installed", "已安装") : pick("Not installed", "未安装")}">${icon(on ? "circle-check" : "circle")}</span><button class="btn${on ? " ghost" : ""}">${on ? L("Remove", "移除") : L("Install", "安装")}</button></div>`,
			)
			.join("")}<div><button class="btn ghost">${icon("plus")}${L("Add folder…", "添加文件夹…")}</button></div></div>`,
	hotkey: (row) => {
		const listening = ui.listening === row.k;
		const keys = v.hotkeys[row.k];
		const text = listening
			? L("Press keys…  Esc cancels", "按下按键…  Esc 取消")
			: keys.length
				? hotkeyText(keys)
				: L("Not set", "未设置");
		const clear =
			keys.length && !listening
				? `<button class="btn ghost icon" data-clear="${row.k}" title="${pick("Clear", "清除")}">${icon("x")}</button>`
				: "";
		return `<div class="row-control"><button class="hotkey ${listening ? "listening" : ""}" data-listen="${row.k}">${text}</button>${clear}</div>`;
	},
	excluded: () =>
		`<div class="chips">${v.excluded.map((name) => `<span class="tag">${name}</span>`).join("")}<button class="btn ghost" style="height:24px">${icon("plus")}${L("Add window", "添加窗口")}</button></div><div class="hint">${L("Over Remote Desktop or a streaming app, FrameEver windows stay visible.", "通过远程桌面或串流软件使用时，帧刻的窗口会留在画面里。")}</div>`,
	presets: () =>
		`<div class="preset-list">${[
			["WASD + mouse", "WASD + 鼠标", false],
			["Full keyboard", "全键盘", false],
			["Gamepad", "手柄", false],
			["My fighting stick", "我的摇杆", "Edit", "编辑"],
			["hitbox-layout", "hitbox-layout", "Rename", "重命名"],
		]
			.map(
				([en, zh, own, ownZh]) =>
					`<div class="preset-line"><span class="grow">${L(en, zh)}</span>${own ? `<button class="btn ghost icon" title="${pick(own, ownZh)}">${icon("pencil")}</button><button class="btn ghost icon" title="${pick("Remove", "移除")}">${icon("trash")}</button>` : `<span class="hint">${L("Built in", "内置")}</span>`}</div>`,
			)
			.join(
				"",
			)}</div><div class="chips"><button class="btn">${icon("plus")}${L("New preset…", "新建预设…")}</button><button class="btn ghost">${icon("import")}${L("Import…", "导入…")}</button></div>`,
	terms: () =>
		`<div class="chips">${v.terms.map((term) => `<span class="tag on">${term}</span>`).join("")}</div><div class="input">${icon("plus")}<input data-ph-en="Add a term" data-ph-zh="添加词条" placeholder="${pick("Add a term", "添加词条")}"></div>`,
	folder: (row, broken) =>
		`<div class="path">${icon("folder")}<span>C:\\Users\\you\\Videos\\FrameEver</span></div>${broken ? `<div class="warn">${icon("triangle-alert")}<span>${L("This folder isn't available. New projects go to the default folder until it's back.", "这个文件夹当前不可用。恢复之前，新项目会保存到默认文件夹。")}</span></div>` : ""}<div class="chips"><button class="btn">${L("Change folder", "更改文件夹")}</button><button class="btn ghost">${icon("folder-open")}${L("Show folder", "显示文件夹")}</button></div><div class="hint">${L("Previous folders. Their projects stay in the library.", "以前用过的文件夹，里面的项目仍在资源库中。")}</div><div class="path"><span>D:\\Old recordings</span><button class="btn ghost icon" title="${pick("Remove", "移除")}">${icon("x")}</button></div>`,
	template: () =>
		`<div class="input"><input data-range="template" value="${v.template}"></div><div class="hint">${L("Preview", "预览")}: FrameEver_2026-10-30_14-05-00_Safari</div><div class="chips">${["{recording_mode}", "{app}", "{target_name}", "{date}", "{time}", "{random}"].map((token) => `<button class="tag chip-btn" data-token="${token}">${token}</button>`).join("")}</div>`,
	rules: () => {
		const rules = [
			[
				["Compress long Instant recordings", "压缩较长的即时录制"],
				[
					"When an Instant recording finishes, if longer than 10 min",
					"即时录制完成后，时长超过 10 分钟",
				],
				["Export MP4 to D:\\Clips", "导出 MP4 到 D:\\Clips"],
			],
			[
				["Open exports folder", "打开导出文件夹"],
				["When an export finishes", "导出完成后"],
				["Open folder", "打开文件夹"],
			],
		];
		return `<div class="group-card">${rules.map(([name, when, then], index) => `<div class="rule"><button class="btn ghost icon" data-rule="${index}">${icon(ui.ruleOpen === index ? "chevron-down" : "chevron-right")}</button><div class="grow"><b style="font-weight:500">${L(...name)}</b><small>${L(...when)} → ${L(...then)}</small></div><button class="btn ghost">${L("Test", "测试")}</button><button class="switch on" style="border:0"></button></div>${ui.ruleOpen === index ? `<div class="rule-editor"><div class="rule-line"><span>${L("When", "当")}</span><button class="pick-select"><span>${L("Recording finished", "录制完成")}</span>${icon("chevron-down")}</button></div><div class="rule-line"><span>${L("If", "如果")}</span><button class="pick-select"><span>${L("Duration", "时长")}</span>${icon("chevron-down")}</button><div class="input" style="width:90px"><input value="10 min"></div><button class="btn ghost">${icon("plus")}${L("Condition", "条件")}</button></div><div class="rule-line"><span>${L("Then", "那么")}</span><button class="pick-select"><span>${L("Export", "导出")}</span>${icon("chevron-down")}</button><button class="btn ghost">${icon("plus")}${L("Action", "操作")}</button></div></div>` : ""}`).join("")}</div><div class="chips" style="margin-top:10px"><button class="btn primary">${icon("plus")}${L("Add rule", "添加规则")}</button><button class="btn ghost">${L("From template", "从模板添加")}</button></div>`;
	},
	version: (row, still) => {
		const state = ui.updateState;
		const right = {
			idle: `<button class="btn">${L("Check for updates", "检查更新")}</button>`,
			checking: `<button class="btn" disabled>${L("Checking…", "正在检查…")}</button>`,
			latest: `<span class="hint">${L("You're up to date", "已是最新版本")}</span><button class="btn ghost">${L("Check again", "再次检查")}</button>`,
			downloading: `<span class="hint tnum">${L("Downloading 1.2.1… 42%", "正在下载 1.2.1… 42%")}</span><div class="progress" style="width:120px"><i style="width:42%"></i></div>`,
			ready: `<button class="btn primary">${L("Restart to update", "重启以更新")}</button>`,
			failed: `<span class="hint">${L("Couldn't check for updates.", "无法检查更新。")}</span><button class="btn">${L("Try again", "再试一次")}</button>`,
		}[state];
		return `<div class="group-card about-head"><div class="logo">F</div><div class="grow"><b style="font-weight:600">FrameEver · 帧刻</b>${still ? FE.doodle("UNDERLINE", { width: 110, still }) : drawOnce("UNDERLINE", 110)}<div class="hint">${L("Version", "版本")} 1.2.0</div></div>${right}</div>`;
	},
	changelog: () => {
		const list = ui.logOlder ? LOG : LOG.slice(0, LOG_FIRST);
		const older = LOG.length - LOG_FIRST;
		return `<div class="group-card log">${list.map((entry, index) => logEntry(entry, index, index === list.length - 1 && ui.logOlder)).join("")}${ui.logOlder ? "" : `<div class="log-end"><button class="btn ghost" data-logolder>${L(`Older versions · ${older}`, `更早的版本 · ${older}`)}${icon("chevron-down", "sm")}</button></div>`}</div>`;
	},
	credits: () =>
		`<div class="hint">${L("Based on Cap (AGPL-3.0). Icons: Lucide (ISC), Tabler (MIT). Chinese font: HarmonyOS Sans by Huawei.", "基于 Cap（AGPL-3.0）。图标：Lucide（ISC）、Tabler（MIT）。中文字体：华为 HarmonyOS Sans。")}</div>`,
};

const infoButton = (key, [en, zh]) =>
	`<span class="info-wrap"><button class="info-btn ${ui.popup === `info-${key}` ? "on" : ""}" data-popup="info-${key}" aria-label="${pick("More about this", "了解更多")}">${icon("info")}</button>${ui.popup === `info-${key}` ? `<span class="info-pop">${L(en, zh)}</span>` : ""}</span>`;
const bitrateSpan = [2, 400];
const bitrateAt = (position) =>
	Math.round(bitrateSpan[0] * (bitrateSpan[1] / bitrateSpan[0]) ** position);
const bitratePosition = (mbps) =>
	Math.log(mbps / bitrateSpan[0]) / Math.log(bitrateSpan[1] / bitrateSpan[0]);
const studioQualityExtras = () => {
	const bitrate =
		v.studioQ === "custom"
			? `<div class="bitrate-line"><span class="bitrate-label">${L("Bitrate", "码率")}${infoButton("bitrate", ["Screen video only; the camera keeps its own quality. Higher keeps more detail and makes larger files.", "只用于屏幕画面，摄像头保持自己的画质。码率越高，细节越多，文件也越大。"])}</span><input type="range" min="0" max="1" step="0.001" value="${bitratePosition(v.bitrate)}" data-bitrate aria-label="${pick("Bitrate", "码率")}" aria-valuetext="${v.bitrate} Mbps" style="accent-color:var(--primary)"><span class="tnum hint bitrate-value">${v.bitrate} Mbps</span></div>`
			: "";
	return `${bitrate}<div class="hint resolution-line">${L("This display records at 2560 × 1440", "这台显示器按 2560 × 1440 录制")}${infoButton("resolution", ["Windows and areas record at their own size.", "窗口和区域按它们自己的大小录制。"])}</div>`;
};
const follows = (row) =>
	row.depIs ? v[row.dep] === row.depIs : Boolean(v[row.dep]);
const rowHtml = (row) => {
	if (row.bare) return controls[row.c](row);
	const off = row.dep && !follows(row);
	if (off && ui.flash !== row.k) return "";
	const label = `<div class="row-label"><b>${L(row.en, row.zh)}${row.info ? infoButton(row.k, row.info) : ""}</b>${row.den ? `<small>${L(row.den, row.dzh)}</small>` : ""}</div>`;
	const stacked = row.stack || row.c === "tiers";
	const hideLabel =
		row.c === "folder" ||
		row.c === "template" ||
		row.c === "excluded" ||
		row.c === "credits" ||
		row.c === "agents";
	return `<div class="row ${stacked ? "stack" : ""} ${row.dep || row.k === "zoom" ? "dep" : ""} ${off || (row.k === "zoom" && !v.autoZoom) ? "off" : ""} ${ui.flash === row.k ? "flash" : ""}" id="row-${row.k}">${hideLabel ? "" : label}${controls[row.c](row)}</div>`;
};
const groupHtml = (group) => {
	const bare = group.rows.every((row) => row.bare);
	return `<div class="group">${group.en ? `<h4>${L(group.en, group.zh)}</h4>` : ""}${bare ? group.rows.map(rowHtml).join("") : `<div class="group-card">${group.rows.map(rowHtml).join("")}</div>`}</div>`;
};
const pageHtml = (section) => {
	const hint =
		section.id === "shortcuts"
			? `<div class="warn" style="margin-bottom:12px;${ui.conflict || ui.needMod ? "" : "display:none"}">${icon("triangle-alert")}<span>${ui.needMod ? L("Add Ctrl, Alt or Shift so typing doesn't trigger it.", "加上 Ctrl、Alt 或 Shift，免得打字时误触发。") : L(`Moved here from "${ui.conflict?.en}", which now has no shortcut.`, `已从“${ui.conflict?.zh}”移到这里，那一项现在没有快捷键。`)}</span></div>`
			: "";
	return hint + section.groups.map(groupHtml).join("");
};
const titleBar = (extra = "") =>
	`<div class="titlebar">${extra}<span class="grow"></span><span class="caption">${icon("minus")}</span><span class="caption">${icon("square")}</span><span class="caption">${icon("x")}</span></div>`;
const searchBox = (cls = "") =>
	`<div class="input ${cls}">${icon("search")}<input data-search value="${ui.search}" data-ph-en="Search settings  Ctrl+F" data-ph-zh="搜索设置  Ctrl+F" placeholder="${pick("Search settings  Ctrl+F", "搜索设置  Ctrl+F")}"></div>`;
const matches = () => {
	const q = ui.search.trim().toLowerCase();
	if (!q) return [];
	return allRows().filter(({ row, section }) =>
		[row.en, row.zh, row.den, row.dzh, section.en, section.zh].some((text) =>
			text?.toLowerCase().includes(q),
		),
	);
};
const resultList = () => {
	const hits = matches();
	if (hits.length === 0)
		return `<div class="empty">${drawOnce("LENS", 76)}${L(`Nothing matches "${ui.search}"`, `没有匹配“${ui.search}”的设置`)}</div>`;
	return `<div class="group-card">${hits.map(({ row, section, group }) => `<button class="result" data-jump="${row.k}"><span><b style="font-weight:500">${L(row.en, row.zh)}</b>${row.den ? `<small>${L(row.den, row.dzh)}</small>` : ""}</span><span class="where">${L(section.en, section.zh)}${group.en && group.en !== row.en ? ` › ${L(group.en, group.zh)}` : ""}</span></button>`).join("")}</div>`;
};

const renderA = () => {
	const section = sections.find((entry) => entry.id === ui.page);
	const nav = sections
		.map(
			(entry) =>
				`${entry.cluster ? `<i class="nav-gap"></i>` : ""}<button class="nav-item ${!ui.search && entry.id === ui.page ? "on" : ""}" data-page="${entry.id}">${icon(entry.icon)}${L(entry.en, entry.zh)}${entry.id === "about" && ui.updateState === "ready" ? `<span class="badge klein" style="margin-left:auto">1</span>` : ""}</button>`,
		)
		.join("");
	const content = ui.search
		? `<div class="page-title">${L("Results", "搜索结果")}</div><div class="page-sub">${L(`${matches().length} settings`, `${matches().length} 项设置`)}</div>${resultList()}`
		: `<div class="page-title">${L(section.en, section.zh)}</div><div class="page-sub">${L(section.sumEn, section.sumZh)}</div>${pageHtml(section)}`;
	return `<div class="win"><div class="body"><aside class="side"><div class="side-head">${searchBox()}</div><div class="side-list">${nav}</div></aside><div style="flex:1;min-width:0;display:flex;flex-direction:column">${titleBar()}<div class="content" data-scroll>${content}</div></div></div></div>`;
};

const stage = document.getElementById("stage");
const render = () => {
	const scroller = stage.querySelector("[data-scroll]");
	const top = scroller?.scrollTop ?? 0;
	const search = document.activeElement?.matches?.("#stage [data-search]");
	const caret = search ? document.activeElement.selectionStart : 0;
	stage.innerHTML = renderA();
	const next = stage.querySelector("[data-scroll]");
	if (next) next.scrollTop = top;
	if (search) {
		const input = stage.querySelector("[data-search]");
		input.focus();
		input.setSelectionRange(caret, caret);
	}
};
const jump = (key) => {
	const { section } = rowOf(key);
	ui.page = section.id;
	ui.search = "";
	ui.flash = key;
	render();
	document.getElementById(`row-${key}`)?.scrollIntoView({ block: "center" });
	setTimeout(() => {
		ui.flash = null;
	}, 1300);
};

document.addEventListener("click", (event) => {
	const target = event.target.closest("button, [data-popup]");
	if (event.target.closest("#state-stage")) return handleState(target);
	if (!event.target.closest("#stage")) return;
	const data = target?.dataset ?? {};
	if (data.pick) {
		const [k, value] = data.pick.split(":");
		v[k] = value;
		ui.popup = null;
	} else if (data.toggle) {
		v[data.toggle] = !v[data.toggle];
	} else if (data.popup) {
		ui.popup = ui.popup === data.popup ? null : data.popup;
	} else if (data.page) {
		ui.page = data.page;
		ui.popup = null;
		stage.querySelector("[data-scroll]").scrollTop = 0;
	} else if (data.jump) {
		return jump(data.jump);
	} else if (data.listen) {
		ui.listening = ui.listening === data.listen ? null : data.listen;
		ui.conflict = null;
		ui.needMod = false;
	} else if (data.clear) {
		v.hotkeys[data.clear] = [];
	} else if (data.log) {
		if (ui.logOpen.has(data.log)) ui.logOpen.delete(data.log);
		else ui.logOpen.add(data.log);
	} else if (data.logmore) {
		if (ui.logMore.has(data.logmore)) ui.logMore.delete(data.logmore);
		else ui.logMore.add(data.logmore);
	} else if (data.logolder !== undefined) {
		ui.logOlder = true;
	} else if (data.whatsnew !== undefined) {
		return;
	} else if (data.rule) {
		ui.ruleOpen = ui.ruleOpen === Number(data.rule) ? -1 : Number(data.rule);
	} else if (data.token) {
		v.template = `${v.template}_${data.token}`;
	} else if (ui.popup) {
		ui.popup = null;
	} else return;
	render();
});
document.addEventListener("input", (event) => {
	if (event.target.matches("#stage [data-search]")) {
		ui.search = event.target.value;
		render();
	} else if ("bitrate" in event.target.dataset) {
		v.bitrate = bitrateAt(Number(event.target.value));
		event.target.setAttribute("aria-valuetext", `${v.bitrate} Mbps`);
		event.target.nextElementSibling.textContent = `${v.bitrate} Mbps`;
	} else if (event.target.dataset.range) {
		const key = event.target.dataset.range;
		const { unit, digits } = event.target.dataset;
		v[key] = event.target.value;
		event.target.nextElementSibling.textContent = `${Number(v[key]).toFixed(Number(digits))}${unit}`;
	}
});
const padStops = [0, 0.5, 1];
const dropOnPad = (pad, event) => {
	const box = pad.getBoundingClientRect();
	const along = (at, start, length) => {
		const share = Math.min(1, Math.max(0, (at - start) / length));
		return padStops.find((stop) => Math.abs(stop - share) < 0.04) ?? share;
	};
	const place = {
		x: along(event.clientX, box.left, box.width),
		y: along(event.clientY, box.top, box.height),
	};
	v[pad.dataset.pad] = place;
	const knob = pad.querySelector(".pos-knob");
	knob.style.left = `${place.x * 100}%`;
	knob.style.top = `${place.y * 100}%`;
};
document.addEventListener("pointerdown", (event) => {
	const pad = event.target.closest?.("#stage [data-pad]");
	if (!pad) return;
	pad.setPointerCapture(event.pointerId);
	dropOnPad(pad, event);
});
document.addEventListener("pointermove", (event) => {
	const pad = event.target.closest?.("#stage [data-pad]");
	if (pad?.hasPointerCapture(event.pointerId)) dropOnPad(pad, event);
});
document.addEventListener("keydown", (event) => {
	if (ui.listening) {
		event.preventDefault();
		if (event.key === "Escape") {
			ui.listening = null;
			ui.needMod = false;
			ui.conflict = null;
			return render();
		}
		if (["Control", "Shift", "Alt", "Meta"].includes(event.key)) return;
		const keys = [
			event.ctrlKey && "Ctrl",
			event.altKey && "Alt",
			event.shiftKey && "Shift",
		].filter(Boolean);
		const isFn = /^F\d+$/.test(event.key);
		if (!keys.length && !isFn) {
			ui.needMod = true;
			return render();
		}
		const combo = [
			...keys,
			event.key.length === 1 ? event.key.toUpperCase() : event.key,
		];
		const holder = Object.entries(v.hotkeys).find(
			([key, value]) => key !== ui.listening && value.join() === combo.join(),
		);
		ui.needMod = false;
		ui.conflict = null;
		if (holder) {
			ui.conflict = rowOf(holder[0]).row;
			v.hotkeys[holder[0]] = [];
		}
		v.hotkeys[ui.listening] = combo;
		ui.listening = null;
		return render();
	}
	const listen = event.target.dataset?.listen;
	if (listen && (event.key === "Delete" || event.key === "Backspace")) {
		event.preventDefault();
		v.hotkeys[listen] = [];
		return render();
	}
	if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
		event.preventDefault();
		stage.querySelector("[data-search]")?.focus();
		return;
	}
	if (event.key === "Escape" && ui.search) {
		ui.search = "";
		return render();
	}
	if (event.key === "Enter" && event.target.matches?.("#stage [data-search]")) {
		const first = matches()[0];
		if (first) jump(first.row.k);
		return;
	}
});

const stateTabs = [
	["update", "Update states", "更新状态"],
	["folder", "Folder unavailable", "文件夹不可用"],
	["nomatch", "No search results", "没有搜索结果"],
	["norules", "No automations", "没有自动化"],
];
const updateStates = [
	["idle", "Idle", "空闲"],
	["checking", "Checking", "检查中"],
	["latest", "Up to date", "已是最新"],
	["downloading", "Downloading", "下载中"],
	["ready", "Ready", "可重启"],
	["failed", "Failed", "失败"],
];
const handleState = (target) => {
	if (target?.dataset.ustate) {
		ui.updateState = target.dataset.ustate;
		renderStates();
		render();
	}
};
const renderStates = () => {
	document.getElementById("state-tabs").innerHTML = stateTabs
		.map(
			([key, en, zh]) =>
				`<button class="btn ${ui.stateTab === key ? "primary" : ""}" data-tab="${key}">${L(en, zh)}</button>`,
		)
		.join("");
	const body = {
		update: () =>
			`<div class="win short" style="padding:14px"><div class="chips" style="margin-bottom:12px">${updateStates.map(([key, en, zh]) => `<button class="btn ${ui.updateState === key ? "primary" : "ghost"}" data-ustate="${key}">${L(en, zh)}</button>`).join("")}</div>${controls.version(null, true)}<p class="hint" style="margin:10px 0 0">${L("Ready also puts a count on About in the sidebar. Variant A shows it; the others show a badge on the matching row.", "就绪时侧栏“关于”上出现数字，方案 A 如此；其他方案在对应行显示徽标。")}</p></div>`,
		folder: () =>
			`<div class="win short" style="padding:14px"><div class="group-card"><div class="row stack">${controls.folder(null, true)}</div></div></div>`,
		nomatch: () =>
			`<div class="win short" style="padding:14px"><div class="empty">${FE.doodle("LENS", { width: 76 })}${L('Nothing matches "wxyz"', "没有匹配“wxyz”的设置")}</div></div>`,
		norules: () =>
			`<div class="win short" style="padding:14px"><div class="empty">${FE.doodle("FLOW", { width: 84 })}<div>${L("Rules you add appear here.", "你添加的规则会显示在这里。")}</div><button class="btn primary">${icon("plus")}${L("Add rule", "添加规则")}</button></div></div>`,
	}[ui.stateTab]();
	document.getElementById("state-stage").innerHTML = body;
};
document.addEventListener("click", (event) => {
	const tab = event.target.closest("[data-tab]");
	if (tab) {
		ui.stateTab = tab.dataset.tab;
		renderStates();
	}
});

const openCards = [
	[
		["Where it opens from", "从哪里打开"],
		[
			"The gear in the main window, tray Settings, Ctrl+, in any FrameEver window, and palette results. Palette results land on the row and flash it. Only one settings window exists; opening again focuses it.",
			"主窗口的齿轮、托盘的设置、任何帧刻窗口里按 Ctrl+,、命令面板结果。面板结果跳到那一行并闪一下。设置窗口只有一个，再次打开时聚焦它。",
		],
	],
	[
		["What happens to the other windows", "其他窗口怎么办"],
		[
			"Nothing hides. The recording window stays where it is and stops being on top while settings is open, so it never covers settings; it is on top again when settings closes. The library stays where it is.",
			"什么都不隐藏。录制窗口留在原处，设置开着时暂时不置顶，不会盖住设置；设置关闭后恢复置顶。资源库留在原处不动。",
		],
	],
	[
		["Window", "窗口"],
		[
			"An ordinary resizable window, 880 × 640, minimum 720 × 520. It reopens on the last page within a session; a fresh launch starts on General. Esc clears search and never closes the window; Ctrl+W closes it. Tab reaches every control: Enter opens a dropdown or starts recording a shortcut, Delete clears a focused shortcut, and the arrow keys, Page Up/Down and Home/End move the zoom slider.",
			"普通可调整大小的窗口，880 × 640，最小 720 × 520。同一次运行内回到上次的页面，重新启动后从通用开始。Esc 只清空搜索，不关窗口；Ctrl+W 关闭。Tab 能走到每个控件：Enter 打开下拉框或开始录入快捷键，Delete 清除选中的快捷键，方向键、Page Up/Down 和 Home/End 调整缩放滑块。",
		],
	],
];
document.getElementById("open-grid").innerHTML = openCards
	.map(
		([title, text]) =>
			`<div class="card"><h3>${L(...title)}</h3><p>${L(...text)}</p></div>`,
	)
	.join("");

const removed = [
	[
		["Recordings page", "录制文件页"],
		["Moves to the library", "移到资源库"],
		"—",
	],
	[["Screenshots page", "截图页"], ["Moves to the library", "移到资源库"], "—"],
	[
		["Always show dock icon", "始终显示程序坞图标"],
		["macOS only: hidden on Windows", "仅 macOS：Windows 上隐藏"],
		"—",
	],
	[
		["MacBook notch", "MacBook 刘海"],
		["macOS only: hidden on Windows", "仅 macOS：Windows 上隐藏"],
		"—",
	],
	[
		["Use native app (developer)", "使用原生应用（开发者）"],
		["Removed: the Tauri app is gone", "移除：Tauri 应用已删除"],
		"—",
	],
	[
		["System information (Feedback)", "系统信息（反馈）"],
		[
			"Removed: the version is on About and the diagnostic report records the OS and capture support",
			"移除：版本在“关于”里，系统和捕获支持写在诊断报告里",
		],
		"—",
	],
	[
		["Sidebar version block", "侧栏版本区"],
		["Moves to About", "移到关于"],
		"—",
	],
];
document.getElementById("inv").innerHTML =
	`<table class="inv"><thead><tr><th>${L("Setting", "设置项")}</th><th>${L("Today", "现在在哪")}</th><th>${L("GPUI Kit", "GPUI Kit")}</th></tr></thead><tbody>${sections
		.map(
			(section) =>
				`<tr class="sep"><th colspan="3">${L(section.en, section.zh)}</th></tr>${section.groups
					.flatMap((group) => group.rows)
					.map(
						(row) =>
							`<tr><td>${L(row.en, row.zh)}${row.fresh ? ` <span class="badge klein">${L("New options", "新选项")}</span>` : ""}</td><td>${row.was ? L(...row.was) : L("Shortcuts", "快捷键")}</td><td><code>${row.kit ?? "kbd + custom hotkey capture"}</code></td></tr>`,
					)
					.join("")}`,
		)
		.join(
			"",
		)}<tr class="sep"><th colspan="3">${L("Leaves settings", "离开设置")}</th></tr>${removed.map(([name, where]) => `<tr><td>${L(...name)}</td><td colspan="2">${L(...where)}</td></tr>`).join("")}</tbody></table>`;

const research = [
	[
		["GitHub Releases", "GitHub Releases"],
		[
			"Version in the title with a Latest badge, groups such as New Features, Changes and Bug Fixes, long bodies folded behind Read more, an On this page rail",
			"标题里是版本号和“Latest”徽标，按“新功能、变更、修复”分组，长内容折叠在“Read more”后面，旁边有“On this page”目录",
		],
		[
			"Version first, a fixed set of groups, folding. Left: the rail (the pane is 640 px wide) and the asset table. It has no mark for the version you run, so the Installed icon is ours",
			"采用：版本号领头、固定几组、折叠。不要：目录栏（窗格只有 640 px 宽）和附件表。它没有“你正在用的版本”的标记，所以“已安装”图标是我们加的",
		],
	],
	[
		["Linear", "Linear"],
		[
			"A feed under date headings, no version numbers, a bold lead on each bullet, Older updates at the bottom",
			"按日期标题排的信息流，没有版本号，每条以加粗词开头，底部是“Older updates”",
		],
		[
			"Older versions stay one click away instead of paging; the bold area lead stays as the group heading. Left: dates as the only anchor, we have versions",
			"采用：旧版本放在一次点击之后，不分页；加粗的领头词对应我们的分组小标题。不要：只用日期做锚点，我们有版本号",
		],
	],
	[
		["Raycast", "Raycast"],
		[
			"Version, date and a hero image per release; New, Improvements and Fixes with an area label on each item; numbered pages",
			"每版有版本号、日期和一张主图；分“新功能、改进、修复”，每条带领域标签；分页",
		],
		[
			"The three buckets and the version-date header. Left: platform tabs and numbered pages",
			"采用：三个分组和“版本号 + 日期”的标题。不要：平台标签页和页码",
		],
	],
	[
		["Screen Studio", "Screen Studio"],
		[
			"Version heading, full date plus a relative one, a headline sentence and large images on major releases only, Also new by area, then Fixes",
			"版本标题，完整日期加相对日期；只有大版本才有一句概括和大图；其余按领域写“Also new”，最后是修复",
		],
		[
			"A headline and pictures only where a version has highlights; the rest is text. Left: relative dates, which go stale on a page that is kept open",
			"采用：只有带亮点的版本才有概括句和画面，其余是文字。不要：相对日期，页面开着不动时会过时",
		],
	],
	[
		["Zed", "Zed"],
		[
			"Version, date, month groups, a Stable and Preview switch, features by area, Bug Fixes, Breaking Changes, a version index",
			"版本号、日期、按月分组，有 Stable / Preview 切换，按领域列功能，再是 Bug Fixes、Breaking Changes，还有版本索引",
		],
		[
			"Newest first with one version open. Left: the channel switch (FrameEver has one channel) and the index (the timeline is the index)",
			"采用：最新的在前，只展开一个版本。不要：通道切换（帧刻只有一个通道）和索引（时间线本身就是索引）",
		],
	],
	[
		["VS Code", "VS Code"],
		[
			"A Release highlights list with anchors, video or WebP inline, sections by area, a versions sidebar; the notes open in an editor tab after an update, with an opt-out",
			"“Release highlights”列表带锚点，视频或 WebP 内嵌，按领域分节，旁边有版本侧栏；更新后在编辑器标签页打开，可以关掉",
		],
		[
			"Highlights ahead of the long list, inline motion, shown once after an update with a way back. Left: the sidebar",
			"采用：亮点放在长列表前面、画面内嵌、更新后只显示一次并能再打开。不要：侧栏",
		],
	],
	[
		["Obsidian", "Obsidian"],
		[
			"Date heading, New, Improvements and No longer broken with a count beside each heading, pagination. Its in-app modal was not checked",
			"日期标题，“New / Improvements / No longer broken”三组，标题旁有条数，分页。应用内弹窗没有核实",
		],
		[
			"The count beside each group heading, which tells how long a collapsed group is. Left: pagination",
			"采用：分组标题旁的条数，折叠时一眼知道有多长。不要：分页",
		],
	],
	[
		["Cursor", "Cursor"],
		[
			"Date and category, a title and a summary per entry, not versioned",
			"日期加类别，每条有标题和摘要，不按版本",
		],
		[
			"The one-sentence summary under each header. Left: no version numbers",
			"采用：每个标题下面一句话的摘要。不要：没有版本号这一点",
		],
	],
	[
		["Arc", "Arc"],
		[
			"Release pages could not be fetched; a search snippet describes an update banner in the sidebar",
			"发行说明页面抓取不到；搜索摘要里只提到侧栏的更新横幅",
		],
		["Nothing taken: not enough seen", "没有采用：看到的不够"],
	],
];
const takeaways = [
	[
		["Shape", "形状"],
		[
			"A version timeline, newest first. Each version is a header (number, date, installed mark) over its summary line; the newest is open, the rest are collapsed to the summary",
			"按版本排的时间线，最新的在前。每个版本是一个标题（版本号、日期、已安装标记）加下面的概括句；最新的展开，其余折叠成概括句",
		],
	],
	[
		["Groups", "分组"],
		[
			"新增 / 改进 / 修复 keep their headings, each with its count, and show the first three lines, then Show N more",
			"新增 / 改进 / 修复保留小标题，各带条数，先显示前三条，再用“再显示 N 条”展开",
		],
	],
	[
		["Highlights", "亮点"],
		[
			"Only a version with a highlights block shows pictures: five stills, the first frame of each shipped clip, and Open What's new. Older versions have no media on disk, so they show the summary and the groups only",
			"只有带亮点块的版本才显示画面：五张静帧，就是随版本打包的每段短片的第一帧，加“打开新内容”。旧版本磁盘上没有媒体，只显示概括句和分组",
		],
	],
	[
		["Installed", "已安装"],
		[
			"A filled dot on the rail and a check icon with a tooltip. Nothing we looked at marks it, and the words stay in the tooltip",
			"时间线上一个实心圆点，加一个带提示的对勾图标。我们看过的页面都没有这个标记，文字放在提示里",
		],
	],
	[
		["Older", "更早"],
		[
			"Older versions · N under the fourth entry, one click, no pages and no rail",
			"第四条下面是“更早的版本 · N”，点一下展开，不分页，不放目录栏",
		],
	],
	[
		["Language", "语言"],
		[
			"The English window shows Chinese for the lines under the groups, because the changelog is Chinese only; the 1.2.0 summary and highlights have English twins",
			"英文窗口里分组下面的各条仍是中文，因为更新日志只有中文；1.2.0 的概括句和亮点有英文对应",
		],
	],
	[
		["Avoided", "不做"],
		[
			"A sidebar or table of contents, a hero image on every entry, asset tables, reaction or contributor lists, per-line links, a tab row, one long fully open page",
			"侧栏或目录、每个版本都放主图、附件表、表情反应或贡献者列表、每行一个链接、标签行、一整页全展开",
		],
	],
];
const renderResearch = () => {
	document.getElementById("res").innerHTML =
		`<table class="inv"><thead><tr><th>${L("Page", "页面")}</th><th>${L("What it does", "它怎么做")}</th><th>${L("Taken and left", "采用和不要")}</th></tr></thead><tbody>${research.map(([name, does, took]) => `<tr><td>${L(...name)}</td><td>${L(...does)}</td><td>${L(...took)}</td></tr>`).join("")}</tbody></table><h3 class="res-h">${L("What this page takes from them", "这一页从中取了什么")}</h3><table class="inv"><tbody>${takeaways.map(([name, what]) => `<tr><td>${L(...name)}</td><td>${L(...what)}</td></tr>`).join("")}</tbody></table>`;
};

const copy = {
	"t-live": ["Settings window", "设置窗口"],
	"l-live": [
		"The settings window in Klein Field. Ten pages: what every recording shares, then one page for each recording mode. A row is a label with one control on the right; options that follow a switch appear under it once it is on. Search, shortcuts, dropdowns and switches all respond; press Ctrl+Shift+A on another shortcut row to see a conflict.",
		"Klein Field 下的设置窗口。10 页：先是所有录制共用的，再是每种录制模式各一页。一行就是一个标签加右边一个控件；跟着某个开关的选项，开了才出现在它下面。搜索、快捷键、下拉框、开关都能操作；在别的快捷键行按 Ctrl+Shift+A 可以看到冲突处理。",
	],
	"t-states": ["States", "状态"],
	"l-states": [
		"The states that the live window doesn't show on its own.",
		"实时窗口里不会自己出现的状态。",
	],
	"t-open": ["Opening and closing", "打开和关闭"],
	"l-open": ["Decided with the structure.", "随结构一起定。"],
	"t-res": ["Changelog research", "更新日志的调研"],
	"l-res": [
		"Release-history pages read on 2026-12-09, and what the Changelog page took from each. The page itself is the About page of the prototype above, under What's new.",
		"2026-12-09 读过的发行说明页面，以及更新日志这一页从每个页面取了什么。这一页本身就是上面原型里“关于”页的“更新日志”。",
	],
	"t-inv": ["Every setting", "全部设置项"],
	"l-inv": [
		"Where each current setting lands, and the GPUI Kit part that draws it. All page and row bodies use setting::{SettingPage, SettingGroup, SettingItem}.",
		"每个现有设置项的去向和绘制它的 GPUI Kit 组件。页面和行都用 setting::{SettingPage, SettingGroup, SettingItem}。",
	],
};
for (const [id, pair] of Object.entries(copy))
	document.getElementById(id).innerHTML = L(...pair);

FE.shell({
	here: "settings",
	depth: 1,
	sections: [
		["live", "Prototype", "原型"],
		["states", "States", "状态"],
		["opening", "Opening", "打开和关闭"],
		["changelog", "Changelog", "更新日志"],
		["inventory", "Every setting", "全部设置项"],
	],
});
FE.onChange(() => {
	renderResearch();
	render();
	renderStates();
});
renderResearch();
render();
renderStates();
