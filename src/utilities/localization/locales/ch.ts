import type { Locale } from '../index'

/** Китайская (упрощённая) локализация интерфейса. */
export const ch: Locale = {
	lists: {
		title: '车辆列表',
		trucksCategory: '车辆',
		trailersCategory: '拖车',
		allSources: '所有来源',
		mainSource: '主游戏',
		dlcSource: 'DLC',
		modsSource: '模组',
		editMods: '编辑',
		favoritesSource: '收藏',
		editedSource: '已修改',
		addFavorite: '添加到收藏',
		removeFavorite: '从收藏中移除',
		editedMark: '文件已修改',
		modMark: '模组',
		allTypes: '所有类别',
		heavyType: '重型',
		heavyDutyType: '超重型',
		highwayType: '公路型',
		offroadType: '越野型',
		scoutType: '侦察型',
		specialType: '特殊型',
		search: '按名称搜索',
		nothingFound: '未找到任何内容',
		noGameFiles: '未找到游戏文件。请选择 initial.pak 以解包。',
		openArchive: '选择 initial.pak',
		unpacking: '正在解包...',
		unpacked: '已解包文件：{}',
		retry: '重试',
		filtersToggle: '筛选',
		cardsMode: '卡片',
		listMode: '列表',
		export: '导出',
		import: '导入',
		reset: '重置',
		resetConfirm: '将文件、相关文档、附加组件和操作重置为游戏值并写入？',
		exported: '已导出属性：{}',
		imported: '已导入属性：{}',
		resetCount: '已重置字段：{}',
		resetEmpty: '此文件没有默认值',
		resetEmptyMod: '模组文件没有默认值',
		resetAlready: '参数已符合游戏值',
		resetActionsCount: '已恢复操作：{}',
		resetActionsSkipped: '未能恢复操作：{}',
		cancel: '取消',
		close: '关闭'
	},

	welcome: {
		title: '初始设置',
		language: '程序语言',
		gameData: '游戏数据',
		hint: '请选择游戏文件夹或 initial.pak 文件',
		gameFolder: '游戏文件夹',
		initialFile: 'initial.pak',
		next: '下一步',
		invalidFolder: '所选文件夹中没有 initial.pak。请选择游戏文件夹或该文件。',
		unpacking: '正在解包...',
		unpacked: '已解包文件：{}',
		loadError: '无法读取设置',
		foundArchive: '已找到存档',
		unpackFound: '解包此存档',
		archiveMissing: '未找到存档，请选择游戏文件夹'
	},

	menu: {
		file: '文件',
		backup: '备份',
		settings: '设置',
		help: '帮助',
		openFiles: '打开文件',
		updateArchive: '更新压缩包',
		unpackArchive: '解压缩包',
		exit: '退出',
		openBackup: '打开',
		saveBackup: '保存',
		restoreBackup: '还原',
		openSettings: '设置',
		reset: '重置',
		resetConfirm: '重置设置并删除已解压的游戏数据、备份和模组？',
		uninstall: '卸载程序',
		uninstallConfirm: '运行程序卸载程序？',
		version: '版本',
		howToUse: '如何使用',
		github: 'Github',
		youtube: 'YouTube(RU)',
		support: '支持',
		recoverPrevious: '游戏更新后恢复参数'
	},

	/** 压缩包完整性窗口。 */
	archive: {
		changedTitle: '压缩包已更改',
		changedText: '解压后 initial.pak 已更改：游戏已更新或压缩包被手动替换。禁止写入该压缩包，否则旧文件会回滚更新。请重新读取压缩包：当前解压副本将保存在 backups/previous_initial。打开的文档将被关闭，未保存的更改将丢失。',
		unknownTitle: '压缩包未校验',
		unknownText: '没有保存的压缩包指纹，因此禁止写入。请重新读取压缩包，以便将解压后的文件与当前 initial.pak 进行比对。打开的文档将被关闭，未保存的更改将丢失。',
		previousReplaced: '下次重新读取压缩包时，backups/previous_initial 中的副本将被替换。请在此之前恢复已保存的参数。',
		refresh: '重新读取压缩包',
		cancel: '取消'
	},

	/** 与压缩包和文档相关的后台操作。 */
	operations: {
		title: '正在执行操作',
		unpack: '正在解包压缩包',
		refresh: '正在重新读取压缩包',
		update: '正在更新压缩包',
		save: '正在保存文档',
		sync: '正在同步模组',
		recovery: '正在恢复参数',
		archive: '正在打包压缩包…',
		files: '{} / {}',
		cancel: '取消',
		cancelled: '操作已取消。已完成的步骤已保留。',
		busy: '另一个操作正在执行：请等待其完成。'
	},

	/** 游戏更新后恢复参数。 */
	recovery: {
		title: '恢复参数',
		intro: '游戏已更新：新版 initial.pak 中部分参数发生了变化。程序将恢复你在编辑器中保存的值，不会改动你没有编辑过的字段。如果同一个字段你和游戏都修改了，程序会询问保留哪个值。',
		empty: '没有可恢复的内容：新版游戏没有已保存的修改。',
		restore: '恢复',
		later: '稍后',
		discard: '删除副本',
		discardConfirm: '删除上次解压的副本？之后将无法再恢复已保存的参数。',
		laterNote: '可以推迟恢复，之后从“备份”菜单启动。在副本被删除之前，下次重新读取压缩包时它将被替换。',
		modsNote: '已跳过模组记录：{}。游戏不会替换模组，因此不会恢复它们的参数。',
		noHistory: '没有修改历史',
		conflictsTitle: '参数冲突',
		conflictsText: '这些字段你和游戏都修改过。请选择保留哪个值：你保存的值或游戏的新值。',
		mine: '我的',
		game: '游戏的',
		mineAll: '全部用我的',
		gameAll: '全部用游戏的',
		legacyRestore: '从旧文件恢复字段',
		legacySkip: '保留新值',
		legacyText: '该文件没有修改历史：下方列出了新旧版本中所有不同的字段。恢复会覆盖这些字段的游戏值；如果游戏本身修改过它们，这些修改将会丢失。',
		apply: '应用',
		progress: '正在恢复',
		building: '正在构建压缩包...',
		cancel: '取消',
		close: '关闭',
		restored: '已恢复',
		willApply: '将应用的字段数：{}',
		unchanged: '无变化',
		skipped: '已跳过',
		failed: '错误',
		cancelled: '恢复已取消。已应用的文件已保存，副本仍保留。',
		archiveChanged: '恢复期间压缩包发生了变化。请重新读取压缩包并重试恢复。',
		dirtyDocs: '存在未保存的文档：请保存或关闭它们后重试。',
		busy: '恢复正在进行中。',
		planStale: '恢复计划已过期：请重新检查冲突。',
		kind: {
			truck: '卡车',
			trailer: '拖车',
			engines: '发动机',
			gearboxes: '变速箱',
			suspensions: '悬挂',
			winches: '绞盘',
			wheels: '车轮组',
			wheel: '车轮',
			addon: '附加装置'
		},
		state: {
			ready: '可以恢复',
			missingSource: '缺少旧文件',
			missingTarget: '缺少新文件'
		}
	},

	setup: {
		title: '游戏数据',
		paths: '程序路径',
		dataRoot: '数据目录',
		mode: '存储模式',
		modeInstalled: '安装版',
		modePortable: '便携版',
		modeDev: '开发模式',
		classes: '游戏文件',
		mainTemp: '已解包数据',
		backupFolder: '备份目录',
		backupInitial: 'initial.pak 备份',
		game: '游戏文件',
		archivePath: 'initial.pak 路径',
		noPath: '未选择压缩包',
		choose: '选择',
		unpack: '解包',
		unpackConfirm: '将先备份压缩包，然后重新解包游戏文件。是否继续？',
		unpacked: '已解包文件：{}',
		backup: '备份',
		backedUp: '备份已保存：{}',
		update: '更新压缩包',
		updateMod: '将模组写入 .pak',
		updated: '已更新条目：{}',
		verify: '检查',
		verified: '已检查条目：{}',
		restore: '从备份恢复',
		restoreConfirm: '用数据目录中的副本替换 initial.pak？未保存的压缩包更改将会丢失。',
		restored: '已从备份恢复压缩包',
		mods: '模组',
		noMods: '未添加模组',
		foundMods: '找到的模组',
		addSelected: '添加所选',
		noFoundMods: '未找到模组',
		addMod: '添加模组 (.pak)',
		syncMods: '更新模组',
		removeMod: '从列表中移除模组',
		modeConfirm: '更改数据存储模式？程序的 JSON 文件将移动到新目录，游戏文件和备份需要重新解包。',
		modeSwitched: '模式已更改。已移动文件：{}。请重新启动程序。',
		restartConfirm: '现在重新启动程序？',
		restart: '重新启动',
		cancel: '取消',
		saved: '设置已保存',
		loadError: '无法读取设置'
	},

	/** 压缩包副本。 */
	backups: {
		title: '压缩包副本',
		empty: '没有压缩包副本',
		dated: '带日期的副本',
		original: '1.4.0',
		size: '大小',
		date: '日期',
		restore: '恢复',
		refresh: '刷新',
		confirm: '恢复此副本？',
		confirmText: 'initial.pak 文件将被所选副本替换并立即重新读取。打开的文档必须已保存。',
		done: '已恢复文件：{}'
	},

	/** 程序设置。 */
	settings: {
		title: '设置',
		language: '程序语言',
		updates: '更新程序',
		mods: '编辑模组',
		advanced: '高级模式',
		portable: '便携模式',
		backupLimit: '保留的压缩包副本数量',
		backupLimitHint: '每个副本都是完整的 initial.pak'
	},

	/** 导入 1.4.0 数据。 */
	legacy: {
		title: '1.4.0 数据',
		found: '找到 1.4.0 数据',
		hint: '迁移设置、列表、模组和备份。游戏文件将重新解包。',
		notFound: '未找到 1.4.0 数据',
		favorites: '收藏',
		edited: '已修改',
		mods: '模组',
		backup: 'initial.pak 备份',
		previousInitial: '上次解包副本',
		initialPath: '游戏路径',
		initialPathMissing: '未找到存档文件',
		import: '迁移',
		chooseFolder: '手动选择文件夹',
		later: '以后',
		importing: '正在迁移数据...',
		done: '迁移完成',
		copied: '已复制：收藏 {}，已修改 {}，模组 {}',
		backupsCopied: '已复制备份：{}',
		previousCopied: 'previous_initial 副本已迁移',
		skipped: '已跳过',
		errors: '错误',
		configApplied: '设置、语言和游戏路径已迁移',
		configKept: '程序已配置：设置未改动',
		reloadHint: '重新加载窗口后列表将更新',
		modsHint: '刷新模组列表时将解包模组',
		uninstall: '请仅使用其卸载程序删除旧版本',
		reload: '重新加载',
		close: '关闭',
		settingsButton: '迁移 1.4.0 数据',
		dirty: '请先保存打开文档的更改',
		manualKind: '手动选择',
		installedKind: '安装版',
		portableKind: '便携版'
	},


	editor: {
		title: '编辑器',
		type: '类型',
		trucks: '车辆与拖车',
		noGameFiles: '未找到游戏文件。请选择 initial.pak 以解包。',
		openArchive: '选择 initial.pak',
		unpacking: '正在解包...',
		unpacked: '已解包文件：{}',
		refresh: '刷新',
		save: '保存',
		saved: '已保存',
		exportEpf: '导出参数',
		importEpf: '导入参数',
		exported: '已导出属性：{}',
		imported: '已导入属性：{}',
		unsaved: '有未保存的更改',
		name: '名称',
		files: '文件',
		main: '主要',
		openFile: '打开文件',
		inputMin: '最小值：{}',
		inputMax: '最大值：{}',
		inputDefault: '默认值：{}',
		inputGreenArea: '绿色区域：{}',
		inputYellowArea: '黄色区域：{}',
		inputRedArea: '红色区域：{}',
		available: '可用',
		notAvailable: '不可用',
		engineDriven: '发动机',
		batteryDriven: '电池',
		wheelExtra: '额外',
		reset: '重置',
		resetDocument: '全部重置',
		resetConfirm: '将文档的所有参数重置为原始值？',
		resetCount: '已重置字段：{}。请不要忘记保存更改',
		resetEmpty: '这些文档没有默认值',
		resetAlready: '参数已符合游戏值',
		resetMissing: '无默认值的文档：{}',
		resetTitle: '重置参数',
		resetMain: '主文件',
		resetRelated: '发动机、变速箱、悬挂、绞盘、车轮',
		resetAddons: '配件',
		resetAddonsHint: '卡车的所有可安装配件，包括未打开的',
		resetActions: '吊车、拖车和「土匪香蕉」',
		resetActionsHint: '将吊车、拖车和「土匪香蕉」恢复到游戏基础状态',
		resetPartialMark: '完全重置后会移除「已修改」标记',
		resetActionsCount: '已恢复操作数：{}',
		resetActionsSkipped: '未恢复操作数：{}',
		resetAddonsBusy: '正在重置配件…',
		resetAddonsMissing: '无默认值：{} 个配件',
		resetUnmarkFailed: '无法移除「已修改」标记：{}',
		resetBaselineMissing: '没有基础操作状态：文件不在游戏导出中（模组或新文件）',
		discardConfirm: '更改未保存将会丢失。关闭编辑器？',
		loadError: '无法打开文件',
		cancel: '取消',
		close: '关闭',
		yes: '是',
		no: '否',
		texts: '文本',
		control: '操控',
		winch: '绞车',
		winches: '绞车',
		wheels: '车轮',
		wheel: '车轮',
		extraWheel: '附加车轮',
		wheelSizes: '可用车轮尺寸',
		wheelSet: '车轮组',
		suspension: '悬架',
		suspensions: '悬架',
		suspensionSet: '悬架组',
		frontSuspension: '前悬架',
		middleSuspension: '中悬架',
		rearSuspension: '后悬架',
		gearbox: '变速箱',
		gearboxes: '变速箱',
		gearboxParams: '变速箱参数',
		gears: '挡位',
		gear: '挡位',
		reverseGear: '倒挡',
		highGear: '高速挡',
		engine: '发动机',
		engines: '发动机',
		fuel: '油箱',
		physicsModel: '物理模型',
		extra: '其他',
		trailerInner: '有用的内容',
		massLabel: '重量',
		trailerMass: '拖车重量',
		fuelMass: '燃料重量',
		trailerOther: '其他',
		unlock: '解锁',
		tire: '轮胎',
		truck: '卡车',
		trailer: '拖车',
		russia: '俄罗斯',
		usa: '美国',
		cas: '中亚',
		ne: '北欧',
		findOnMap: '在地图上查找',
		byRank: '按等级解锁',
		torqueDefault: '始终驱动',
		torqueFull: '全轮驱动时驱动',
		torqueNone: '从动',
		torqueConnectable: '由配件决定',
		diffLockAlways: '始终启用',
		diffLockInstalled: '可安装',
		diffLockUninstalled: '不可安装',
		diffLockNone: '无',
		wheelFront: '前',
		wheelMiddle: '中',
		wheelRear: '后',
		drive: '驱动',
		addonsContent: '配件内容',
		loadAddons: '加载配件',
		loadingAddons: '正在加载配件...',
		addonFilter: '按名称筛选',
		noAddons: '未找到配件',
		installedAddons: '已安装',
		createTruckData: '创建 TruckData 块',
		addonSockets: '配件插槽',
		socket: '插槽',
		shift: '位移',
		addSocket: '添加插槽',
		addShift: '添加位移',
		moveUp: '上移',
		moveDown: '下移',
		removeConfirm: '删除该元素？',
		cranes: '起重机',
		crane: '起重机',
		cranesWarnTitle: '注意！',
		cranesWarnMessage: '移除起重机前必须先将其从车辆上卸下。',
		banditCrane: 'Bandit 香蕉',
		banditWarnMessage: '使用需要已购买的 KRS 58 "Bandit" 车辆 DLC。',
		trailers: '拖车',
		scoutTrailers: '侦察车拖车',
		truckTrailers: '普通拖车',
		add: '添加',
		remove: '删除',
		externalChange: {
			title: '文件已在编辑器外被修改',
			text: '已打开文档的文件在磁盘上发生了变化。是从磁盘重新读取，还是保留您未保存的修改？',
			reload: '从磁盘重新读取',
			keep: '保留我的修改',
			files: '已修改的文件'
		}
	},

	updateAlert: {
		title: '更新',
		available: '有新版本的程序可用（{}）',
		installer: '安装程序 (.exe)',
		portable: '便携版 (.zip)',
		update: '更新',
		ignore: '忽略',
		downloading: '正在下载更新',
		downloaded: '下载完成。正在启动安装程序...',
		downloadError: '下载更新失败',
		close: '关闭'
	},

	/** 界面错误消息。 */
	errors: {
		dirty: '请先保存打开文档的更改'
	},

	whatsNew: {
		title: '本版本的更新内容',
		changes: [
			'程序已迁移到 Tauri（Rust）：体积更小、内存占用更低',
			'便携版以 .zip 压缩包提供',
			'需要 Windows 10 或 11（x64）和 WebView2'
		]
	},

	dictionaries: {
		engine: {
			name: '标题',
			responsiveness: '引擎转速增加的速度',
			responsivenessDesc: '发动机的响应性（转速提升的速度）',
			fuelConsumption: '油耗',
			fuelConsumptionDesc: '发动机的基础油耗',
			damagedConsumptionModifier: '损伤时油耗增加的倍数',
			damagedConsumptionModifierDesc: '发动机损坏时油耗变化的最大值',
			torque: '马力',
			torqueDesc: '发动机功率',
			damagedMinTorqueModifier: '损坏时马力输出倍数',
			damagedMinTorqueModifierDesc: '发动机损伤达到损坏阈值时的功率倍数',
			damagedMaxTorqueModifier: '严重损坏时马力输出倍数',
			damagedMaxTorqueModifierDesc: '发动机接近完全损坏（耐久降至 0）时的功率倍数',
			brakesDelay: '制动延迟',
			brakesDelayDesc: '刹车时的延迟',
			maxDeltaAngVel: '加速的减速',
			maxDeltaAngVelDesc: '车轮最大角加速度的限制值。该值越小，车辆加速越慢',
			criticalDamageThreshold: '损坏阈值',
			criticalDamageThresholdDesc: '临界损坏阈值。超过该阈值后油耗和发动机功率会发生变化',
			damageCapacity: '血量',
			damageCapacityDesc: '发动机可承受的损伤量'
		},

		gearbox: {
			name: '标题',
			awdConsumptionModifier: '全轮驱动打开时油耗的倍数',
			awdConsumptionModifierDesc: '使用全轮驱动时油耗变化的系数',
			criticalDamageThreshold: '损坏阈值',
			criticalDamageThresholdDesc: '变速箱开始出现故障迹象（跳挡和油耗增加）的损伤阈值',
			damageCapacity: '血量',
			damageCapacityDesc: '变速箱可承受的损伤量',
			damagedConsumptionModifier: '损伤时油耗增加的倍数',
			damagedConsumptionModifierDesc: '变速箱完全损坏时油耗达到的最大倍数',
			fuelConsumption: '油耗',
			fuelConsumptionDesc: '变速箱的基础油耗',
			idleFuelConsumption: '怠速时的油耗',
			idleFuelConsumptionDesc: '车辆静止且发动机运转时的油耗倍数',
			minBreakFreq: '最低跳挡频率',
			minBreakFreqDesc: '耐久达到临界阈值时变速箱跳挡的最低频率',
			maxBreakFreq: '最高跳挡频率',
			maxBreakFreqDesc: '耐久接近零时变速箱跳挡的最高频率'
		},

		gearboxParams: {
			isHighGearExists: '高速挡',
			isHighGearExistsDesc: '是否可用高速挡',
			isLowerPlusGearExists: '低速+',
			isLowerPlusGearExistsDesc: '是否可用低速+（一挡）挡位',
			isLowerGearExists: '低速',
			isLowerGearExistsDesc: '是否可用低速挡（一挡速度的 45%）',
			isManualLowGear: '微调',
			isManualLowGearDesc: '是否可用精确调节',
			isLowerMinusGearExists: '低速-',
			isLowerMinusGearExistsDesc: '是否可用低速-挡（一挡速度的 20%）'
		},

		gear: {
			angVel: '车轮最大角速度',
			angVelDesc: '该挡位下车轮的最大角速度',
			fuelModifier: '燃油消耗',
			fuelModifierDesc: '该挡位下的油耗倍数'
		},

		suspension: {
			wheelType: '车轮类型',
			height: '悬架的高度',
			heightDesc: '悬架高度',
			strength: '悬架的硬度',
			strengthDesc: '悬架刚度',
			damping: '悬架的阻尼',
			dampingDesc: '降低振动的速度和强度',
			suspensionMin: '悬架最小行程',
			suspensionMinDesc: '最小悬架行程（悬架完全压缩时车轮可达到的位置）',
			suspensionMax: '悬架最大行程(悬空时)',
			suspensionMaxDesc: '最大悬架行程（悬架正常且刚度为 0、车轮悬空时车轮可达到的位置）',
			brokenSuspensionMax: '悬架损坏时的最大行程',
			brokenSuspensionMaxDesc: '损坏悬架的最大行程'
		},

		suspensionSet: {
			name: '标题',
			damageCapacity: '血量',
			damageCapacityDesc: '悬架可承受的损伤量',
			criticalDamageThreshold: '损坏阈值',
			criticalDamageThresholdDesc: '悬架的临界损伤阈值',
			brokenWheelDamageMultiplier: '车轮损坏伤害倍数',
			brokenWheelDamageMultiplierDesc: '轮胎被击穿时悬架损伤增加的系数'
		},

		winch: {
			name: '标题',
			length: '长度',
			lengthDesc: '绞车绳索的最大长度',
			strengthMult: '力量',
			isEngineIgnitionRequired: '动力来源',
			isEngineIgnitionRequiredDesc: '发动机熄火时绞车是否仍可工作'
		},

		truckWinch: {
			winchLength: '绞车的长度',
			winchLengthDesc: '绞车绳索的最大长度',
			strengthMult: '绞车的动力'
		},

		truckWheel: {
			torque: '驱动器',
			torqueDesc: '车轮驱动类型',
			steeringAngle: '转弯角度',
			steeringAngleDesc: '转向时车轮的最大转角',
			steeringCastor: '倾斜角度',
			steeringCastorDesc: '车轮朝转向方向的倾斜角度',
			suspensionHeight: '悬架的高度',
			suspensionHeightDesc: '车轮悬架高度',
			suspensionStrength: '悬架的硬度',
			suspensionStrengthDesc: '车轮悬架刚度'
		},

		wheels: {
			damageCapacity: '血量',
			radius: '半径',
			width: '宽度',
			radiusRear: '后轮半径',
			widthRear: '后轮宽度'
		},

		wheel: {
			mass: '重量',
			radius: '半径',
			width: '宽度',
			damageCapacity: '血量'
		},

		truckData: {
			backSteerSpeed: '车轮回正速度',
			backSteerSpeedDesc: '转向后方向盘回到初始位置的速度',
			diffLockType: '差速器锁',
			engineStartDelay: '发动机启动延迟',
			engineStartDelayDesc: '按下“启动发动机”后的延迟',
			exhaustStartTime: '排气的开始时间',
			exhaustStartTimeDesc: '排气的开始时间',
			responsiveness: '方向盘灵敏度',
			responsivenessDesc: '转向灵敏度',
			steerSpeed: '转方向盘速度',
			steerSpeedDesc: '方向盘转动速度'
		},

		addonTruckData: {
			fuelCapacity: '燃油容量',
			fuelCapacityDesc: '配件中的燃油量',
			waterCapacity: '水容量',
			waterCapacityDesc: '配件中的水量',
			repairsCapacity: '修理零件数量',
			repairsCapacityDesc: '配件中的修理零件数量',
			wheelRepairsCapacity: '备胎数量',
			wheelRepairsCapacityDesc: '配件中的备胎数量'
		},

		truckGameData: {
			country: '国家',
			countryDesc: '车辆可购买的所在地区'
		},

		addonSlots: {
			quantity: '装载货物的格数',
			quantityDesc: '货物槽位数量'
		},

		addonSocket: {
			names: '配件名称',
			namesBlock: '被屏蔽的配件',
			defaultAddon: '默认配件'
		},

		compatibleWheels: {
			scale: '车轮尺寸',
			type: '标题'
		},

		fuelTank: {
			damageCapacity: '血量',
			damageCapacityDesc: '油箱可承受的损伤量'
		},

		gameData: {
			price: '价格',
			priceDesc: '商店中物品 / 车辆的价格。对车辆而言这只是基础价格，不包含在商店购买时标准配置的费用',
			unlockByExploration: '解锁条件',
			unlockByExplorationDesc: '物品 / 车辆是否通过在地图上的搜索（侦察）解锁',
			unlockByRank: '解锁等级',
			unlockByRankDesc: '达到哪个等级后解锁物品 / 车辆。若通过侦察解锁则此项被忽略'
		},

		uiDesc: {
			uiDesc: '描述',
			uiDescDesc: '物品描述',
			uiName: '名称',
			uiNameDesc: '物品名称',
			uiIcon328x458: '图标'
		},

		physicsBody: {
			mass: '重量',
			centerOfMassOffset: '车辆重心调整'
		},

		rim: {
			name: '标题'
		},

		tire: {
			name: '标题',
			mass: '重量',
			rearMassScale: '质量比例'
		},

		wheelFriction: {
			bodyFriction: '在干土地上的摩擦力',
			bodyFrictionDesc: '与地面（无泥浆和其他物体）的摩擦',
			bodyFrictionAsphalt: '在公路上的摩擦力',
			bodyFrictionAsphaltDesc: '与路面的摩擦',
			substanceFriction: '在泥浆里的摩擦力',
			substanceFrictionDesc: '与泥浆的摩擦',
			isIgnoreIce: '在冰上驾驶',
			isIgnoreIceDesc: '车轮在冰面上是否有良好的抓地力'
		}
	}
}