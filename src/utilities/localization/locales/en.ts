import type { Locale } from '../index'

/** Английская локализация интерфейса. */
export const en: Locale = {
	lists: {
		title: 'Vehicle list',
		trucksCategory: 'Trucks',
		trailersCategory: 'Trailers',
		allSources: 'All sources',
		mainSource: 'Main game',
		dlcSource: 'DLC',
		modsSource: 'Mods',
		editMods: 'Change',
		favoritesSource: 'Favorites',
		editedSource: 'Edited',
		addFavorite: 'Add to favorites',
		removeFavorite: 'Remove from favorites',
		editedMark: 'File is edited',
		modMark: 'Mod',
		allTypes: 'All types',
		heavyType: 'Heavy',
		heavyDutyType: 'Heavy duty',
		highwayType: 'Highway',
		offroadType: 'Offroad',
		scoutType: 'Scout',
		specialType: 'Special',
		search: 'Search by name',
		nothingFound: 'Nothing found',
		noGameFiles: 'Game files not found. Choose initial.pak to unpack them.',
		openArchive: 'Choose initial.pak',
		unpacking: 'Unpacking...',
		unpacked: 'Unpacked files: {}',
		retry: 'Retry',
		filtersToggle: 'Filters',
		cardsMode: 'Cards',
		listMode: 'List',
		export: 'Export',
		import: 'Import',
		reset: 'Reset',
		resetConfirm: 'Reset the file, related documents, addons and actions to the game values and write them?',
		exported: 'Attributes exported: {}',
		imported: 'Attributes imported: {}',
		resetCount: 'Fields reset: {}',
		resetEmpty: 'This file has no default values',
		resetEmptyMod: 'Mod files have no default values',
		resetAlready: 'The parameters already match the game values',
		resetActionsCount: 'Actions restored: {}',
		resetActionsSkipped: 'Actions not restored: {}',
		cancel: 'Cancel',
		close: 'Close'
	},

	welcome: {
		title: 'Initial setup',
		language: 'Program language',
		gameData: 'Game data',
		hint: 'Choose the game folder or the initial.pak file itself',
		gameFolder: 'Game folder',
		initialFile: 'initial.pak',
		next: 'Next',
		invalidFolder: 'No initial.pak in the selected folder. Choose the game folder or the file manually.',
		unpacking: 'Unpacking...',
		unpacked: 'Unpacked files: {}',
		loadError: 'Failed to read the settings',
		foundArchive: 'Found archive',
		unpackFound: 'Unpack this archive',
		archiveMissing: 'Archive not found, choose the game folder'
	},

	menu: {
		file: 'File',
		backup: 'Backup',
		settings: 'Settings',
		help: 'Help',
		openFiles: 'Open Files',
		updateArchive: 'Update archive',
		unpackArchive: 'Unpack archive',
		exit: 'Exit',
		openBackup: 'Open',
		saveBackup: 'Save',
		restoreBackup: 'Restore',
		openSettings: 'Settings',
		reset: 'Reset',
		resetConfirm: 'Reset settings and delete unpacked game data, backup and mods?',
		uninstall: 'Uninstall the program',
		uninstallConfirm: 'Run the program uninstaller?',
		version: 'Version',
		howToUse: 'How to use',
		github: 'Github',
		youtube: 'YouTube(RU)',
		support: 'Support',
		recoverPrevious: 'Restore parameters after a game update'
	},

	/** Archive integrity window. */
	archive: {
		changedTitle: 'The archive has changed',
		changedText: 'initial.pak changed after unpacking: the game was updated or the archive was replaced manually. Writing to this archive is disabled, otherwise the old files would roll back the update. Re-read the archive: the current unpacked copy will be kept in backups/previous_initial. Open documents will be closed and unsaved changes lost.',
		unknownTitle: 'The archive is not verified',
		unknownText: 'There is no saved archive fingerprint, so writing to it is disabled. Re-read the archive to compare the unpacked files with the current initial.pak. Open documents will be closed and unsaved changes lost.',
		previousReplaced: 'The backups/previous_initial copy will be replaced the next time the archive is re-read. Restore the saved parameters before that.',
		refresh: 'Re-read archive',
		cancel: 'Cancel'
	},

	/** Background operation with the archive and documents. */
	operations: {
		title: 'Operation in progress',
		unpack: 'Unpacking the archive',
		refresh: 'Re-reading the archive',
		update: 'Updating the archive',
		save: 'Saving documents',
		sync: 'Syncing mods',
		recovery: 'Restoring parameters',
		archive: 'Building the archive…',
		files: '{} of {}',
		cancel: 'Cancel',
		cancelled: 'Operation cancelled. Steps already completed are kept.',
		busy: 'Another operation is already running: wait for it to finish.'
	},

	/** Restoring parameters after a game update. */
	recovery: {
		title: 'Restore parameters',
		intro: 'The game has updated: some parameters in the new initial.pak have changed. The program will restore the values you saved in the editor and leave the fields you did not change alone. If both you and the game changed the same field, it will ask which value to keep.',
		empty: 'Nothing to restore: there are no saved edits for the new game version.',
		restore: 'Restore',
		later: 'Later',
		discard: 'Delete copy',
		discardConfirm: 'Delete the copy of the previous unpacked archive? The saved parameters can no longer be restored.',
		laterNote: 'You can postpone the restore and run it later from the Backup menu. Until the copy is deleted, it will be replaced the next time the archive is re-read.',
		modsNote: 'Skipped mod entries: {}. The game does not replace mods, so their parameters are not restored.',
		noHistory: 'No edit history',
		conflictsTitle: 'Parameter conflicts',
		conflictsText: 'Both you and the game changed these fields. Choose which value to keep: the one you saved or the new game value.',
		mine: 'Mine',
		game: 'Game',
		mineAll: 'Mine for all',
		gameAll: 'Game for all',
		legacyRestore: 'Restore fields from the old file',
		legacySkip: 'Keep the new values',
		legacyText: 'There is no edit history for this file: all fields that differ between the old and the new version are listed below. Restoring will overwrite the game values in these fields; if the game changed them, those changes will be lost.',
		apply: 'Apply',
		progress: 'Restoring',
		building: 'Building the archive...',
		cancel: 'Cancel',
		close: 'Close',
		restored: 'Restored',
		willApply: 'Fields to apply: {}',
		unchanged: 'Unchanged',
		skipped: 'Skipped',
		failed: 'Failed',
		cancelled: 'The restore was cancelled. Files already applied are saved and the copy is kept.',
		archiveChanged: 'The archive changed during the restore. Re-read the archive and repeat the restore.',
		dirtyDocs: 'There are unsaved documents: save or close them and try again.',
		busy: 'A restore is already running.',
		planStale: 'The restore plan is stale: check the conflicts again.',
		kind: {
			truck: 'Truck',
			trailer: 'Trailer',
			engines: 'Engines',
			gearboxes: 'Gearboxes',
			suspensions: 'Suspensions',
			winches: 'Winches',
			wheels: 'Wheels',
			wheel: 'Wheel',
			addon: 'Addon'
		},
		state: {
			ready: 'Ready to restore',
			missingSource: 'Old file missing',
			missingTarget: 'New file missing'
		}
	},

	setup: {
		title: 'Game data',
		paths: 'Program paths',
		dataRoot: 'Data directory',
		mode: 'Storage mode',
		modeInstalled: 'Installed',
		modePortable: 'Portable',
		modeDev: 'Development',
		classes: 'Game files',
		mainTemp: 'Unpacked data',
		backupFolder: 'Backups directory',
		backupInitial: 'initial.pak backup',
		game: 'Game files',
		archivePath: 'initial.pak path',
		noPath: 'Archive is not selected',
		choose: 'Choose',
		unpack: 'Unpack',
		unpackConfirm: 'The archive will be backed up first, then the game files will be unpacked again. Continue?',
		unpacked: 'Unpacked files: {}',
		backup: 'Backup',
		backedUp: 'Backup saved: {}',
		update: 'Update archive',
		updateMod: 'Write mod into .pak',
		updated: 'Entries updated: {}',
		verify: 'Verify',
		verified: 'Entries verified: {}',
		restore: 'Restore from backup',
		restoreConfirm: 'Replace initial.pak with the copy from the data directory? Unsaved archive changes will be lost.',
		restored: 'Archive restored from backup',
		mods: 'Mods',
		noMods: 'No mods added',
		foundMods: 'Found mods',
		addSelected: 'Add selected',
		noFoundMods: 'No mods found',
		addMod: 'Add mod (.pak)',
		syncMods: 'Refresh mods',
		removeMod: 'Remove mod from the list',
		modeConfirm: 'Switch the data storage mode? The program JSON files will be moved to the new directory; game files and backups must be unpacked again.',
		modeSwitched: 'Mode changed. Files moved: {}. Restart the program.',
		restartConfirm: 'Restart the program now?',
		restart: 'Restart',
		cancel: 'Cancel',
		saved: 'Settings saved',
		loadError: 'Failed to read the settings'
	},

	/** Archive copies. */
	backups: {
		title: 'Archive copies',
		empty: 'No archive copies',
		dated: 'Dated copy',
		original: '1.4.0',
		size: 'Size',
		date: 'Date',
		restore: 'Restore',
		refresh: 'Refresh',
		confirm: 'Restore this copy?',
		confirmText: 'The initial.pak file will be replaced by the selected copy and re-read immediately. Open documents must be saved.',
		done: 'Files restored: {}'
	},

	/** Программные настройки. */
	settings: {
		title: 'Settings',
		language: 'Program language',
		updates: 'Update the program',
		mods: 'Edit modifications',
		advanced: 'Advanced mode',
		portable: 'Portable mode',
		backupLimit: 'Archive copies to keep',
		backupLimitHint: 'Each copy is a complete initial.pak'
	},

	/** 1.4.0 data import. */
	legacy: {
		title: '1.4.0 data',
		found: '1.4.0 data found',
		hint: 'Transfer settings, lists, mods and backups. Game files will be unpacked again.',
		notFound: '1.4.0 data not found',
		favorites: 'Favorites',
		edited: 'Edited',
		mods: 'Mods',
		backup: 'initial.pak backup',
		previousInitial: 'Previous unpack copy',
		initialPath: 'Game path',
		initialPathMissing: 'archive not found',
		import: 'Transfer',
		chooseFolder: 'Choose folder manually',
		later: 'Later',
		importing: 'Transferring data...',
		done: 'Transfer complete',
		copied: 'Copied: favorites {}, edited {}, mods {}',
		backupsCopied: 'Backups copied: {}',
		previousCopied: 'previous_initial copy transferred',
		skipped: 'Skipped',
		errors: 'Errors',
		configApplied: 'Settings, language and game path transferred',
		configKept: 'The program is already configured: settings were not changed',
		reloadHint: 'Lists will update after the window reloads',
		modsHint: 'Mods will be unpacked when the mod list is refreshed',
		uninstall: 'Remove the old version only with its uninstaller',
		reload: 'Reload',
		close: 'Close',
		settingsButton: 'Transfer 1.4.0 data',
		dirty: 'Save changes in open documents first',
		manualKind: 'chosen manually',
		installedKind: 'installed version',
		portableKind: 'portable version'
	},


	editor: {
		title: 'Editor',
		type: 'Type',
		trucks: 'Trucks and trailers',
		noGameFiles: 'Game files not found. Choose initial.pak to unpack them.',
		openArchive: 'Choose initial.pak',
		unpacking: 'Unpacking...',
		unpacked: 'Unpacked files: {}',
		refresh: 'Refresh',
		save: 'Save',
		saved: 'Saved',
		exportEpf: 'Export parameters',
		importEpf: 'Import parameters',
		exported: 'Exported attributes: {}',
		imported: 'Imported attributes: {}',
		unsaved: 'There are unsaved changes',
		name: 'Name',
		files: 'Files',
		main: 'Main',
		openFile: 'Open file',
		inputMin: 'Minimum: {}',
		inputMax: 'Maximum: {}',
		inputDefault: 'Default: {}',
		inputGreenArea: 'Green area: {}',
		inputYellowArea: 'Yellow area: {}',
		inputRedArea: 'Red area: {}',
		available: 'Available',
		notAvailable: 'Not available',
		engineDriven: 'Engine',
		batteryDriven: 'Battery',
		wheelExtra: 'Extra',
		reset: 'Reset',
		resetDocument: 'Reset all',
		resetConfirm: 'Reset all the document parameters to the original values?',
		resetCount: 'Fields reset: {}. Do not forget to save the changes',
		resetEmpty: 'These documents have no default values',
		resetAlready: 'The parameters already match the game values',
		resetMissing: 'Documents without default values: {}',
		resetTitle: 'Reset parameters',
		resetMain: 'Main file',
		resetRelated: 'Engines, gearboxes, suspensions, winches, wheels',
		resetAddons: 'Addons',
		resetAddonsHint: 'All installable addons of the truck, including not opened ones',
		resetActions: 'Cranes, trailers and "Bandit banana"',
		resetActionsHint: 'Returns cranes, trailers and "Bandit banana" to the base game state',
		resetPartialMark: 'The "edited" mark is removed on a full reset',
		resetActionsCount: 'Actions restored: {}',
		resetActionsSkipped: 'Actions not restored: {}',
		resetAddonsBusy: 'Resetting addons…',
		resetAddonsMissing: 'Without defaults: {} addons',
		resetUnmarkFailed: 'Failed to remove the "edited" mark: {}',
		resetBaselineMissing: 'No base action state: this file is not in the game export (mod or new file)',
		discardConfirm: 'Changes are not saved and will be lost. Close the editor?',
		loadError: 'Failed to open the file',
		cancel: 'Cancel',
		close: 'Close',
		yes: 'Yes',
		no: 'No',
		texts: 'Texts',
		control: 'Control',
		winch: 'Winch',
		winches: 'Winches',
		wheels: 'Wheels',
		wheel: 'Wheel',
		extraWheel: 'Extra wheel',
		wheelSizes: 'Available wheel sizes',
		wheelSet: 'Set of wheels',
		suspension: 'Suspension',
		suspensions: 'Suspensions',
		suspensionSet: 'Suspension set',
		frontSuspension: 'Front suspension',
		middleSuspension: 'Middle suspension',
		rearSuspension: 'Rear suspension',
		gearbox: 'Gearbox',
		gearboxes: 'Gearboxes',
		gearboxParams: 'Gearbox parameters',
		gears: 'Gears',
		gear: 'Gear',
		reverseGear: 'Reverse gear',
		highGear: 'High gear',
		engine: 'Engine',
		engines: 'Engines',
		fuel: 'Fuel tank',
		physicsModel: 'Physics model',
		extra: 'Extra',
		trailerInner: 'Useful content',
		massLabel: 'Mass',
		trailerMass: 'Trailer mass',
		fuelMass: 'Fuel mass',
		trailerOther: 'Other',
		unlock: 'Unlock',
		tire: 'Tire',
		truck: 'Truck',
		trailer: 'Trailer',
		russia: 'Russia',
		usa: 'USA',
		cas: 'Central Asia',
		ne: 'Northern Europe',
		findOnMap: 'Find on map',
		byRank: 'By rank',
		torqueDefault: 'Drive',
		torqueFull: 'Driving with AWD',
		torqueNone: 'Driven',
		torqueConnectable: 'Defined by the addon',
		diffLockAlways: 'Always',
		diffLockInstalled: 'Installed',
		diffLockUninstalled: 'Uninstalled',
		diffLockNone: 'None',
		wheelFront: 'Front',
		wheelMiddle: 'Middle',
		wheelRear: 'Rear',
		drive: 'Drive',
		addonsContent: 'Addons content',
		loadAddons: 'Load addons',
		loadingAddons: 'Loading addons...',
		addonFilter: 'Filter by name',
		noAddons: 'No addons found',
		installedAddons: 'Installed',
		createTruckData: 'Create TruckData',
		addonSockets: 'Addon sockets',
		socket: 'Socket',
		shift: 'Shift',
		addSocket: 'Add socket',
		addShift: 'Add shift',
		moveUp: 'Move up',
		moveDown: 'Move down',
		removeConfirm: 'Delete the element?',
		cranes: 'Cranes',
		crane: 'crane',
		cranesWarnTitle: 'Attention!',
		cranesWarnMessage: 'Before removing the crane, be sure to remove it from the truck.',
		banditCrane: 'Bandit banana',
		banditWarnMessage: 'The purchased DLC with the KRS 58 Bandit car is required for use.',
		trailers: 'Trailers',
		scoutTrailers: 'Scout trailers',
		truckTrailers: 'Conventional trailers',
		add: 'Add',
		remove: 'Delete',
		externalChange: {
			title: 'File changed outside the editor',
			text: 'A file of an open document has changed on disk. Reload it from disk or keep your unsaved changes?',
			reload: 'Reload from disk',
			keep: 'Keep mine',
			files: 'Changed files'
		}
	},

	updateAlert: {
		title: 'Update',
		available: 'A new version of the program is available ({})',
		installer: 'Installer (.exe)',
		portable: 'Portable (.zip)',
		update: 'Update',
		ignore: 'Ignore',
		downloading: 'Downloading the update',
		downloaded: 'Download complete. Starting the installer...',
		downloadError: 'Failed to download the update',
		close: 'Close'
	},

	/** Interface error messages. */
	errors: {
		dirty: 'Save changes in open documents first'
	},

	whatsNew: {
		title: "What's new in the version",
		changes: [
			'The program is moved to Tauri (Rust): smaller size and memory usage',
			'The portable version is shipped as a .zip archive',
			'Windows 10 or 11 (x64) and WebView2 are required'
		]
	},

	dictionaries: {
		engine: {
			name: 'Name',
			responsiveness: 'Responsiveness',
			responsivenessDesc: 'Engine responsiveness (revving speed)',
			fuelConsumption: 'Fuel consumption',
			fuelConsumptionDesc: 'The basic fuel consumption of the engine',
			damagedConsumptionModifier: 'Damage consumption modifier',
			damagedConsumptionModifierDesc: 'The maximum value of the flow rate change in case of engine failure',
			torque: 'Torque',
			torqueDesc: 'Engine power',
			damagedMinTorqueModifier: 'Damaged min torque modifier',
			damagedMinTorqueModifierDesc: 'Power multiplier when engine damage has reached the breakdown threshold',
			damagedMaxTorqueModifier: 'Damaged max torque modifier',
			damagedMaxTorqueModifierDesc: 'Power multiplier when the engine is close to complete breakdown (to 0 strength)',
			brakesDelay: 'Braking delay',
			brakesDelayDesc: 'Braking delay',
			maxDeltaAngVel: 'Max angular velocity delta',
			maxDeltaAngVelDesc: 'The limiter of the maximum angular acceleration of the wheels. The smaller it is, the slower the car accelerates',
			criticalDamageThreshold: 'Critical damage threshold',
			criticalDamageThresholdDesc: 'The threshold of critical failure. After this threshold, the fuel consumption and engine power change',
			damageCapacity: 'Damage capacity',
			damageCapacityDesc: 'The amount of possible damage to the engine'
		},

		gearbox: {
			name: 'Name',
			awdConsumptionModifier: 'AWD consumption modifier',
			awdConsumptionModifierDesc: 'The coefficient of change in fuel consumption when using all-wheel drive',
			criticalDamageThreshold: 'Critical damage threshold',
			criticalDamageThresholdDesc: 'The damage threshold, after which the box begins to show signs of failure - flying gears and increased fuel consumption',
			damageCapacity: 'Damage capacity',
			damageCapacityDesc: 'The amount of possible damage to the gearbox',
			damagedConsumptionModifier: 'Damage consumption modifier',
			damagedConsumptionModifierDesc: 'The maximum fuel consumption multiplier, the consumption comes to this multiplier when the box is completely broken',
			fuelConsumption: 'Fuel consumption',
			fuelConsumptionDesc: 'Basic fuel consumption of the gearbox',
			idleFuelConsumption: 'IDLE fuel consumption',
			idleFuelConsumptionDesc: 'Fuel consumption multiplier when the car is stationary with the engine running',
			minBreakFreq: 'Min. break frequency',
			minBreakFreqDesc: 'The minimum frequency of transmission failure, at the moment when the strength has reached a critical threshold',
			maxBreakFreq: 'Max. break frequency',
			maxBreakFreqDesc: 'The maximum frequency of transmission failure, at the moment when the strength is approaching zero'
		},

		gearboxParams: {
			isHighGearExists: 'High',
			isHighGearExistsDesc: 'Is high gear available',
			isLowerPlusGearExists: 'Lower+',
			isLowerPlusGearExistsDesc: 'Is lower+ (first) gear available',
			isLowerGearExists: 'Lower',
			isLowerGearExistsDesc: 'Is lower gear available (45% of the first gear speed)',
			isManualLowGear: 'Precise adjustment',
			isManualLowGearDesc: 'Is a manual gear available',
			isLowerMinusGearExists: 'Lower-',
			isLowerMinusGearExistsDesc: 'Is lower- available (20% of the first gear speed)'
		},

		gear: {
			angVel: 'Max wheel angular velocity',
			angVelDesc: 'The maximum angular velocity of the wheel in this gear',
			fuelModifier: 'Fuel modifier',
			fuelModifierDesc: 'Fuel consumption multiplier in this gear'
		},

		suspension: {
			wheelType: 'Wheel type',
			height: 'Height',
			heightDesc: 'Suspension height',
			strength: 'Strength',
			strengthDesc: 'Suspension stiffness',
			damping: 'Damping',
			dampingDesc: 'Reducing the speed and intensity of vibrations',
			suspensionMin: 'Minimum suspension height',
			suspensionMinDesc: 'Minimum suspension stroke (The position that the wheel can take when the suspension is fully sagged)',
			suspensionMax: 'Maximum suspension height',
			suspensionMaxDesc: 'Maximum suspension travel (The position that the wheel can take if the suspension is in working condition and its stiffness is zero when the wheel is hanging in the air)',
			brokenSuspensionMax: 'Minimum suspension height in broken condition',
			brokenSuspensionMaxDesc: 'The maximum stroke of a broken suspension'
		},

		suspensionSet: {
			name: 'Name',
			damageCapacity: 'Damage capacity',
			damageCapacityDesc: 'The amount of possible damage to the suspension',
			criticalDamageThreshold: 'Critical damage threshold',
			criticalDamageThresholdDesc: 'Suspension Critical Damage Threshold',
			brokenWheelDamageMultiplier: 'Broken wheel damage multiplier',
			brokenWheelDamageMultiplierDesc: 'The coefficient of increase in suspension damage with a punctured wheel'
		},

		winch: {
			name: 'Name',
			length: 'Length',
			lengthDesc: 'Maximum length of the winch rope',
			strengthMult: 'Strength',
			isEngineIgnitionRequired: 'Works from',
			isEngineIgnitionRequiredDesc: 'Can the winch work with the engine turned off'
		},

		truckWinch: {
			winchLength: 'Winch length',
			winchLengthDesc: 'Maximum length of the winch rope',
			strengthMult: 'Winch strength'
		},

		truckWheel: {
			torque: 'Type of wheel drive',
			torqueDesc: 'Type of wheel drive',
			steeringAngle: 'Steering angle',
			steeringAngleDesc: 'The maximum angle of rotation of the wheel when taxiing',
			steeringCastor: 'Tilt angle',
			steeringCastorDesc: 'The angle of inclination of the wheel in the direction of rotation',
			suspensionHeight: 'Suspension height',
			suspensionHeightDesc: 'Wheel suspension height',
			suspensionStrength: 'Suspension strength',
			suspensionStrengthDesc: 'Wheel suspension stiffness'
		},

		wheels: {
			damageCapacity: 'Damage capacity',
			radius: 'Radius',
			width: 'Width',
			radiusRear: 'Rear wheel radius',
			widthRear: 'Rear wheel width'
		},

		wheel: {
			mass: 'Mass',
			radius: 'Radius',
			width: 'Width',
			damageCapacity: 'Damage capacity'
		},

		truckData: {
			backSteerSpeed: 'Back steer speed',
			backSteerSpeedDesc: 'The speed at which the steering wheel returns to its original position after turning',
			diffLockType: 'Differential lock',
			engineStartDelay: 'Engine start delay',
			engineStartDelayDesc: 'Delay after pressing "turn on the engine"',
			exhaustStartTime: 'Exhaust start time',
			exhaustStartTimeDesc: 'Exhaust start time',
			responsiveness: 'Steering wheel sensitivity',
			responsivenessDesc: 'Steering sensitivity',
			steerSpeed: 'Steer speed',
			steerSpeedDesc: 'Steering wheel rotation speed'
		},

		addonTruckData: {
			fuelCapacity: 'Fuel capacity',
			fuelCapacityDesc: 'The amount of fuel in the addon',
			waterCapacity: 'Water capacity',
			waterCapacityDesc: 'The amount of water in the addon',
			repairsCapacity: 'Repairs capacity',
			repairsCapacityDesc: 'The number of repair parts in the addon',
			wheelRepairsCapacity: 'Wheel repairs capacity',
			wheelRepairsCapacityDesc: 'The number of repair wheels in the addon'
		},

		truckGameData: {
			country: 'Country',
			countryDesc: 'The region where the car is available for purchase'
		},

		addonSlots: {
			quantity: 'Cargo quantity',
			quantityDesc: 'Number of cargo slots'
		},

		addonSocket: {
			names: 'Addon names',
			namesBlock: 'Blocked addons',
			defaultAddon: 'Default addon'
		},

		compatibleWheels: {
			scale: 'Wheel size',
			type: 'Name'
		},

		fuelTank: {
			damageCapacity: 'Damage capacity',
			damageCapacityDesc: 'The amount of permissible damage to the gas tank'
		},

		gameData: {
			price: 'Price',
			priceDesc: 'The cost of the item / truck in the store. In the case of a truck, this is only the basic cost, which does not include the cost of standard equipment when purchased in a store',
			unlockByExploration: 'Unlock method',
			unlockByExplorationDesc: 'Does the item / truck unlock using location search',
			unlockByRank: 'Unlock level',
			unlockByRankDesc: 'Upon reaching which level the item / truck opens. It is ignored if it is worth unlocking by exploration'
		},

		uiDesc: {
			uiDesc: 'Description',
			uiDescDesc: 'Description of the item',
			uiName: 'Name',
			uiNameDesc: 'Name of the item',
			uiIcon328x458: 'Icon'
		},

		physicsBody: {
			mass: 'Mass',
			centerOfMassOffset: 'Center of mass offset'
		},

		rim: {
			name: 'Name'
		},

		tire: {
			name: 'Name',
			mass: 'Mass',
			rearMassScale: 'Mass scale'
		},

		wheelFriction: {
			bodyFriction: 'Body friction',
			bodyFrictionDesc: 'Friction with the ground, without dirt and other objects',
			bodyFrictionAsphalt: 'Body friction asphalt',
			bodyFrictionAsphaltDesc: 'Friction with the road',
			substanceFriction: 'Substance friction',
			substanceFrictionDesc: 'Friction with mud',
			isIgnoreIce: 'Rides on ice',
			isIgnoreIceDesc: 'Does the wheel have good grip on ice'
		}
	}
}