import type { Locale } from '../index'

/** Немецкая локализация интерфейса. */
export const de: Locale = {
	lists: {
		title: 'Fahrzeugliste',
		trucksCategory: 'Autos',
		trailersCategory: 'Anhänger',
		allSources: 'Alle Quellen',
		mainSource: 'Hauptspiel',
		dlcSource: 'DLC',
		modsSource: 'Mods',
		editMods: 'Ändern',
		favoritesSource: 'Favoriten',
		editedSource: 'Geändert',
		addFavorite: 'Zu Favoriten hinzufügen',
		removeFavorite: 'Aus Favoriten entfernen',
		editedMark: 'Datei ist geändert',
		modMark: 'Mod',
		allTypes: 'Alle Klassen',
		heavyType: 'Schwer',
		heavyDutyType: 'Superschwer',
		highwayType: 'Autobahn',
		offroadType: 'Gelände',
		scoutType: 'Späher',
		specialType: 'Spezial',
		search: 'Suche nach Namen',
		nothingFound: 'Nichts gefunden',
		noGameFiles: 'Spieldateien nicht gefunden. Wählen Sie initial.pak aus, um sie zu entpacken.',
		openArchive: 'initial.pak auswählen',
		unpacking: 'Entpacken...',
		unpacked: 'Entpackte Dateien: {}',
		retry: 'Wiederholen',
		filtersToggle: 'Filter',
		cardsMode: 'Karten',
		listMode: 'Liste',
		export: 'Export',
		import: 'Import',
		reset: 'Zurücksetzen',
		resetConfirm: 'Datei, verbundene Dokumente, Addons und Aktionen auf die Spielwerte zurücksetzen und schreiben?',
		exported: 'Exportierte Attribute: {}',
		imported: 'Importierte Attribute: {}',
		resetCount: 'Zurückgesetzte Felder: {}',
		resetEmpty: 'Für diese Datei gibt es keine Standardwerte',
		resetEmptyMod: 'Für Mod-Dateien gibt es keine Standardwerte',
		resetAlready: 'Die Parameter entsprechen bereits den Spielwerten',
		resetActionsCount: 'Aktionen zurückgesetzt: {}',
		resetActionsSkipped: 'Aktionen nicht zurückgesetzt: {}',
		cancel: 'Abbrechen',
		close: 'Schließen'
	},

	welcome: {
		title: 'Ersteinrichtung',
		language: 'Programmsprache',
		gameData: 'Spieldaten',
		hint: 'Wählen Sie den Spielordner oder die Datei initial.pak',
		gameFolder: 'Spielordner',
		initialFile: 'initial.pak',
		next: 'Weiter',
		invalidFolder: 'Im gewählten Ordner gibt es keine initial.pak. Wählen Sie den Spielordner oder die Datei.',
		unpacking: 'Entpacken...',
		unpacked: 'Entpackte Dateien: {}',
		loadError: 'Einstellungen konnten nicht gelesen werden',
		foundArchive: 'Gefundenes Archiv',
		unpackFound: 'Dieses Archiv entpacken',
		archiveMissing: 'Archiv nicht gefunden, wählen Sie den Spielordner'
	},

	menu: {
		file: 'Datei',
		backup: 'Sicherung',
		settings: 'Einstellungen',
		help: 'Hilfe',
		openFiles: 'Dateien öffnen',
		updateArchive: 'Archiv aktualisieren',
		unpackArchive: 'Archiv entpacken',
		exit: 'Beenden',
		openBackup: 'Öffnen',
		saveBackup: 'Sichern',
		restoreBackup: 'Wiederherstellen',
		openSettings: 'Einstellungen',
		reset: 'Zurücksetzen',
		resetConfirm: 'Einstellungen zurücksetzen und entpackte Spieldaten, Sicherung und Mods löschen?',
		uninstall: 'Programm deinstallieren',
		uninstallConfirm: 'Deinstallationsprogramm starten?',
		version: 'Ausführung',
		howToUse: 'Wie benutzt man',
		github: 'Github',
		youtube: 'YouTube(RU)',
		support: 'Unterstützen',
		recoverPrevious: 'Parameter nach einem Spiel-Update wiederherstellen'
	},

	/** Fenster zur Archivintegrität. */
	archive: {
		changedTitle: 'Das Archiv hat sich geändert',
		changedText: 'initial.pak hat sich nach dem Entpacken geändert: Das Spiel wurde aktualisiert oder das Archiv manuell ersetzt. Schreiben in dieses Archiv ist gesperrt, sonst würden alte Dateien das Update zurückrollen. Archiv neu einlesen: Die aktuelle entpackte Kopie bleibt in backups/previous_initial erhalten. Geöffnete Dokumente werden geschlossen, ungespeicherte Änderungen gehen verloren.',
		unknownTitle: 'Das Archiv ist nicht geprüft',
		unknownText: 'Es gibt keinen gespeicherten Archiv-Fingerabdruck, daher ist das Schreiben gesperrt. Lesen Sie das Archiv neu ein, damit die entpackten Dateien mit der aktuellen initial.pak verglichen werden. Geöffnete Dokumente werden geschlossen, ungespeicherte Änderungen gehen verloren.',
		previousReplaced: 'Die Kopie in backups/previous_initial wird beim nächsten Neueinlesen des Archivs ersetzt. Stellen Sie die gespeicherten Parameter vorher wieder her.',
		refresh: 'Archiv neu einlesen',
		cancel: 'Abbrechen'
	},

	/** Hintergrundvorgang mit Archiv und Dokumenten. */
	operations: {
		title: 'Vorgang läuft',
		unpack: 'Archiv wird entpackt',
		refresh: 'Archiv wird neu eingelesen',
		update: 'Archiv wird aktualisiert',
		save: 'Dokumente werden gespeichert',
		sync: 'Mods werden synchronisiert',
		recovery: 'Parameter werden wiederhergestellt',
		archive: 'Archiv wird erstellt…',
		files: '{} von {}',
		cancel: 'Abbrechen',
		cancelled: 'Vorgang abgebrochen. Bereits ausgeführte Schritte bleiben erhalten.',
		busy: 'Ein anderer Vorgang läuft bereits: Warten Sie, bis er beendet ist.'
	},

	/** Wiederherstellung der Parameter nach einem Spiel-Update. */
	recovery: {
		title: 'Parameter wiederherstellen',
		intro: 'Das Spiel wurde aktualisiert: Einige Parameter in der neuen initial.pak haben sich geändert. Das Programm stellt die im Editor gespeicherten Werte wieder her und lässt Felder unverändert, die Sie nicht bearbeitet haben. Haben sowohl Sie als auch das Spiel dasselbe Feld geändert, fragt es, welcher Wert bleiben soll.',
		empty: 'Nichts wiederherzustellen: Für die neue Spielversion gibt es keine gespeicherten Änderungen.',
		restore: 'Wiederherstellen',
		later: 'Später',
		discard: 'Kopie löschen',
		discardConfirm: 'Die Kopie des zuvor entpackten Archivs löschen? Die gespeicherten Parameter können danach nicht mehr wiederhergestellt werden.',
		laterNote: 'Die Wiederherstellung lässt sich aufschieben und später über das Menü „Sicherung“ starten. Solange die Kopie nicht gelöscht ist, wird sie beim nächsten Neueinlesen des Archivs ersetzt.',
		modsNote: 'Übersprungene Mod-Einträge: {}. Das Spiel ersetzt Mods nicht, daher werden ihre Parameter nicht wiederhergestellt.',
		noHistory: 'Keine Änderungshistorie',
		conflictsTitle: 'Parameterkonflikte',
		conflictsText: 'Diese Felder haben sowohl Sie als auch das Spiel geändert. Wählen Sie, welcher Wert bleiben soll: Ihr gespeicherter oder der neue Spielwert.',
		mine: 'Meiner',
		game: 'Spiel',
		mineAll: 'Meiner für alle',
		gameAll: 'Spiel für alle',
		legacyRestore: 'Felder aus der alten Datei wiederherstellen',
		legacySkip: 'Neue Werte behalten',
		legacyText: 'Für diese Datei gibt es keine Änderungshistorie: Unten stehen alle Felder, die sich zwischen alter und neuer Version unterscheiden. Die Wiederherstellung überschreibt die Spielwerte in diesen Feldern; hat das Spiel sie selbst geändert, gehen diese Änderungen verloren.',
		apply: 'Anwenden',
		progress: 'Wiederherstellung',
		building: 'Archiv wird zusammengestellt...',
		cancel: 'Abbrechen',
		close: 'Schließen',
		restored: 'Wiederhergestellt',
		willApply: 'Anzuwendende Felder: {}',
		unchanged: 'Unverändert',
		skipped: 'Übersprungen',
		failed: 'Fehler',
		cancelled: 'Die Wiederherstellung wurde abgebrochen. Bereits angewendete Dateien sind gespeichert, die Kopie bleibt erhalten.',
		archiveChanged: 'Das Archiv hat sich während der Wiederherstellung geändert. Lesen Sie das Archiv neu ein und wiederholen Sie die Wiederherstellung.',
		dirtyDocs: 'Es gibt ungespeicherte Dokumente: Speichern oder schließen Sie sie und versuchen Sie es erneut.',
		busy: 'Es läuft bereits eine Wiederherstellung.',
		planStale: 'Der Wiederherstellungsplan ist veraltet: Prüfen Sie die Konflikte erneut.',
		kind: {
			truck: 'LKW',
			trailer: 'Anhänger',
			engines: 'Motoren',
			gearboxes: 'Getriebe',
			suspensions: 'Federungen',
			winches: 'Seilwinden',
			wheels: 'Räder',
			wheel: 'Rad',
			addon: 'Aufsatz'
		},
		state: {
			ready: 'Bereit zur Wiederherstellung',
			missingSource: 'Alte Datei fehlt',
			missingTarget: 'Neue Datei fehlt'
		}
	},

	setup: {
		title: 'Spieldaten',
		paths: 'Programmpfade',
		dataRoot: 'Datenverzeichnis',
		mode: 'Speichermodus',
		modeInstalled: 'Installierte Version',
		modePortable: 'Portable Version',
		modeDev: 'Entwicklungsmodus',
		classes: 'Spieldateien',
		mainTemp: 'Entpackte Daten',
		backupFolder: 'Sicherungsverzeichnis',
		backupInitial: 'Sicherung von initial.pak',
		game: 'Spieldateien',
		archivePath: 'Pfad zu initial.pak',
		noPath: 'Archiv nicht ausgewählt',
		choose: 'Auswählen',
		unpack: 'Entpacken',
		unpackConfirm: 'Zuerst wird das Archiv gesichert, dann werden die Spieldateien erneut entpackt. Fortfahren?',
		unpacked: 'Entpackte Dateien: {}',
		backup: 'Sicherung',
		backedUp: 'Sicherung gespeichert: {}',
		update: 'Archiv aktualisieren',
		updateMod: 'Mod in .pak schreiben',
		updated: 'Aktualisierte Einträge: {}',
		verify: 'Prüfen',
		verified: 'Geprüfte Einträge: {}',
		restore: 'Aus Sicherung wiederherstellen',
		restoreConfirm: 'initial.pak durch die Kopie aus dem Datenverzeichnis ersetzen? Nicht gespeicherte Archivänderungen gehen verloren.',
		restored: 'Archiv aus der Sicherung wiederhergestellt',
		mods: 'Mods',
		noMods: 'Keine Mods hinzugefügt',
		foundMods: 'Gefundene Mods',
		addSelected: 'Ausgewählte hinzufügen',
		noFoundMods: 'Keine Mods gefunden',
		addMod: 'Mod hinzufügen (.pak)',
		syncMods: 'Mods aktualisieren',
		removeMod: 'Mod aus der Liste entfernen',
		modeConfirm: 'Speichermodus wechseln? Die JSON-Dateien des Programms werden in das neue Verzeichnis verschoben; Spieldateien und Sicherungen müssen erneut entpackt werden.',
		modeSwitched: 'Modus geändert. Verschobene Dateien: {}. Starten Sie das Programm neu.',
		restartConfirm: 'Das Programm jetzt neu starten?',
		restart: 'Neu starten',
		cancel: 'Abbrechen',
		saved: 'Einstellungen gespeichert',
		loadError: 'Einstellungen konnten nicht gelesen werden'
	},

	/** Archivkopien. */
	backups: {
		title: 'Archivkopien',
		empty: 'Keine Archivkopien vorhanden',
		dated: 'Datierte Kopie',
		original: '1.4.0',
		size: 'Größe',
		date: 'Datum',
		restore: 'Wiederherstellen',
		refresh: 'Aktualisieren',
		confirm: 'Kopie wiederherstellen?',
		confirmText: 'Die Datei initial.pak wird durch die ausgewählte Kopie ersetzt und sofort neu eingelesen. Geöffnete Dokumente müssen gespeichert sein.',
		done: 'Wiederhergestellte Dateien: {}'
	},

	/** Programmeinstellungen. */
	settings: {
		title: 'Einstellungen',
		language: 'Programmsprache',
		updates: 'Programm aktualisieren',
		mods: 'Modifikationen bearbeiten',
		advanced: 'Erweiterter Modus',
		portable: 'Portabler Modus',
		backupLimit: 'Anzahl aufzubewahrender Archivkopien',
		backupLimitHint: 'Jede Kopie ist eine vollständige initial.pak'
	},

	/** Import der Daten von 1.4.0. */
	legacy: {
		title: 'Daten von 1.4.0',
		found: 'Daten von 1.4.0 gefunden',
		hint: 'Übertragen Sie Einstellungen, Listen, Mods und Backups. Die Spieldateien werden erneut entpackt.',
		notFound: 'Daten von 1.4.0 nicht gefunden',
		favorites: 'Favoriten',
		edited: 'Geändert',
		mods: 'Mods',
		backup: 'Backup initial.pak',
		previousInitial: 'Kopie der vorherigen Entpackung',
		initialPath: 'Spielpfad',
		initialPathMissing: 'Archiv nicht gefunden',
		import: 'Übertragen',
		chooseFolder: 'Ordner manuell wählen',
		later: 'Später',
		importing: 'Daten werden übertragen...',
		done: 'Übertragung abgeschlossen',
		copied: 'Kopiert: Favoriten {}, geändert {}, Mods {}',
		backupsCopied: 'Kopierte Backups: {}',
		previousCopied: 'Kopie von previous_initial übertragen',
		skipped: 'Übersprungen',
		errors: 'Fehler',
		configApplied: 'Einstellungen, Sprache und Spielpfad übertragen',
		configKept: 'Das Programm ist bereits eingerichtet: Einstellungen unverändert',
		reloadHint: 'Listen werden nach dem Neuladen des Fensters aktualisiert',
		modsHint: 'Mods werden beim Aktualisieren der Mod-Liste entpackt',
		uninstall: 'Alte Version nur mit ihrem Deinstallationsprogramm entfernen',
		reload: 'Neu laden',
		close: 'Schließen',
		settingsButton: 'Daten von 1.4.0 übertragen',
		dirty: 'Speichern Sie zuerst die Änderungen in geöffneten Dokumenten',
		manualKind: 'manuell gewählt',
		installedKind: 'installierte Version',
		portableKind: 'portable Version'
	},


	editor: {
		title: 'Editor',
		type: 'Typ',
		trucks: 'Autos und Anhänger',
		noGameFiles: 'Spieldateien nicht gefunden. Wählen Sie initial.pak aus, um sie zu entpacken.',
		openArchive: 'initial.pak auswählen',
		unpacking: 'Entpacken...',
		unpacked: 'Entpackte Dateien: {}',
		refresh: 'Aktualisieren',
		save: 'Speichern',
		saved: 'Gespeichert',
		exportEpf: 'Parameter exportieren',
		importEpf: 'Parameter importieren',
		exported: 'Exportierte Attribute: {}',
		imported: 'Importierte Attribute: {}',
		unsaved: 'Es gibt nicht gespeicherte Änderungen',
		name: 'Name',
		files: 'Dateien',
		main: 'Haupt',
		openFile: 'Datei öffnen',
		inputMin: 'Minimum: {}',
		inputMax: 'Maximum: {}',
		inputDefault: 'Standard: {}',
		inputGreenArea: 'Grüner Bereich: {}',
		inputYellowArea: 'Gelber Bereich: {}',
		inputRedArea: 'Roter Bereich: {}',
		available: 'Verfügbar',
		notAvailable: 'Nicht verfügbar',
		engineDriven: 'Motor',
		batteryDriven: 'Batterie',
		wheelExtra: 'Extra',
		reset: 'Zurücksetzen',
		resetDocument: 'Alles zurücksetzen',
		resetConfirm: 'Alle Parameter des Dokuments auf die ursprünglichen Werte zurücksetzen?',
		resetCount: 'Zurückgesetzte Felder: {}. Vergessen Sie nicht, die Änderungen zu speichern',
		resetEmpty: 'Für diese Dokumente gibt es keine Standardwerte',
		resetAlready: 'Die Parameter entsprechen bereits den Spielwerten',
		resetMissing: 'Dokumente ohne Standardwerte: {}',
		resetTitle: 'Parameter zurücksetzen',
		resetMain: 'Hauptdatei',
		resetRelated: 'Motoren, Getriebe, Aufhängungen, Winden, Räder',
		resetAddons: 'Addons',
		resetAddonsHint: 'Alle installierbaren Addons des LKWs, auch nicht geöffnete',
		resetActions: 'Kräne, Anhänger und „Bandit-Banane“',
		resetActionsHint: 'Setzt Kräne, Anhänger und „Bandit-Banane“ auf den Basisstand des Spiels zurück',
		resetPartialMark: 'Die Markierung „geändert“ wird beim vollständigen Zurücksetzen entfernt',
		resetActionsCount: 'Wiederhergestellte Aktionen: {}',
		resetActionsSkipped: 'Nicht wiederhergestellte Aktionen: {}',
		resetAddonsBusy: 'Addons werden zurückgesetzt…',
		resetAddonsMissing: 'Ohne Standardwerte: {} Addons',
		resetUnmarkFailed: 'Markierung „geändert“ konnte nicht entfernt werden: {}',
		resetBaselineMissing: 'Kein Basis-Aktionszustand: Datei fehlt im Spiel-Export (Mod oder neue Datei)',
		discardConfirm: 'Änderungen sind nicht gespeichert und gehen verloren. Editor schließen?',
		loadError: 'Datei konnte nicht geöffnet werden',
		cancel: 'Abbrechen',
		close: 'Schließen',
		yes: 'Ja',
		no: 'Nein',
		texts: 'Texte',
		control: 'Steuerung',
		winch: 'Winde',
		winches: 'Winden',
		wheels: 'Räder',
		wheel: 'Rad',
		extraWheel: 'Zusatzrad',
		wheelSizes: 'Verfügbare Radgrößen',
		wheelSet: 'Radsatz',
		suspension: 'Aufhängung',
		suspensions: 'Aufhängungen',
		suspensionSet: 'Aufhängungssatz',
		frontSuspension: 'Vordere Aufhängung',
		middleSuspension: 'Mittlere Aufhängung',
		rearSuspension: 'Hintere Aufhängung',
		gearbox: 'Getriebe',
		gearboxes: 'Getriebe',
		gearboxParams: 'Getriebeparameter',
		gears: 'Gänge',
		gear: 'Gang',
		reverseGear: 'Rückwärtsgang',
		highGear: 'Hoher Gang',
		engine: 'Motor',
		engines: 'Motoren',
		fuel: 'Kraftstofftank',
		physicsModel: 'Physikmodell',
		extra: 'Zusätzlich',
		trailerInner: 'Nützliche Inhalte',
		massLabel: 'Masse',
		trailerMass: 'Gewicht des Anhängers',
		fuelMass: 'Gewicht des Kraftstoffs',
		trailerOther: 'Ander',
		unlock: 'Freischaltung',
		tire: 'Reifen',
		truck: 'Lastwagen',
		trailer: 'Anhänger',
		russia: 'Russland',
		usa: 'USA',
		cas: 'Zentralasien',
		ne: 'Nordeuropa',
		findOnMap: 'Auf der Karte finden',
		byRank: 'Nach Rang',
		torqueDefault: 'Immer angetrieben',
		torqueFull: 'Antrieb bei Allrad',
		torqueNone: 'Angetrieben',
		torqueConnectable: 'Vom Addon bestimmt',
		diffLockAlways: 'Immer aktiv',
		diffLockInstalled: 'Wird installiert',
		diffLockUninstalled: 'Wird nicht installiert',
		diffLockNone: 'Nicht vorhanden',
		wheelFront: 'Vorne',
		wheelMiddle: 'Mitte',
		wheelRear: 'Hinten',
		drive: 'Antrieb',
		addonsContent: 'Addon-Inhalt',
		loadAddons: 'Addons laden',
		loadingAddons: 'Addons werden geladen...',
		addonFilter: 'Nach Namen filtern',
		noAddons: 'Keine Addons gefunden',
		installedAddons: 'Installiert',
		createTruckData: 'TruckData-Block erstellen',
		addonSockets: 'Addon-Sockets',
		socket: 'Socket',
		shift: 'Verschiebung',
		addSocket: 'Socket hinzufügen',
		addShift: 'Verschiebung hinzufügen',
		moveUp: 'Nach oben',
		moveDown: 'Nach unten',
		removeConfirm: 'Element löschen?',
		cranes: 'Kräne',
		crane: 'Kran',
		cranesWarnTitle: 'Achtung!',
		cranesWarnMessage: 'Bevor der Kran entfernt wird, muss er unbedingt vom Fahrzeug abgenommen werden.',
		banditCrane: 'Banditen-Banane',
		banditWarnMessage: 'Für die Verwendung wird das gekaufte DLC mit dem Fahrzeug KRS 58 "Bandit" benötigt.',
		trailers: 'Anhänger',
		scoutTrailers: 'Späher-Anhänger',
		truckTrailers: 'Normale Anhänger',
		add: 'Hinzufügen',
		remove: 'Löschen',
		externalChange: {
			title: 'Datei außerhalb des Editors geändert',
			text: 'Eine Datei eines geöffneten Dokuments wurde auf dem Datenträger geändert. Soll sie erneut von der Festplatte gelesen oder sollen Ihre ungespeicherten Änderungen behalten werden?',
			reload: 'Von der Festplatte neu lesen',
			keep: 'Meine Änderungen behalten',
			files: 'Geänderte Dateien'
		}
	},

	updateAlert: {
		title: 'Erneuerung',
		available: 'Eine neue Version des Programms ist verfügbar ({})',
		installer: 'Installer (.exe)',
		portable: 'Portable (.zip)',
		update: 'Update',
		ignore: 'Ignorieren',
		downloading: 'Update wird heruntergeladen',
		downloaded: 'Download abgeschlossen. Installationsprogramm wird gestartet...',
		downloadError: 'Update konnte nicht heruntergeladen werden',
		close: 'Schließen'
	},

	/** Fehlermeldungen der Oberfläche. */
	errors: {
		dirty: 'Speichern Sie zuerst die Änderungen in geöffneten Dokumenten'
	},

	whatsNew: {
		title: 'Was ist neu in der Version',
		changes: [
			'Das Programm läuft jetzt auf Tauri (Rust): kleiner und sparsamer',
			'Die portable Version wird als .zip-Archiv geliefert',
			'Erfordert Windows 10 oder 11 (x64) und WebView2'
		]
	},

	dictionaries: {
		engine: {
			name: 'Titel',
			responsiveness: 'Empfänglichkeit',
			responsivenessDesc: 'Reaktionsfähigkeit des Motors (Drehzahl)',
			fuelConsumption: 'Kraftstoffverbrauch',
			fuelConsumptionDesc: 'Basiskraftstoffverbrauch durch den Motor',
			damagedConsumptionModifier: 'Schadensverbrauchsmodifikator',
			damagedConsumptionModifierDesc: 'Maximale Durchflussänderung bei Motorschaden',
			torque: 'Drehmoment',
			torqueDesc: 'Motorleistung',
			damagedMinTorqueModifier: 'Beschädigter min Drehmomentmodifikator',
			damagedMinTorqueModifierDesc: 'Leistungsmultiplikator, wenn der Motorschaden die Bruchschwelle erreicht hat',
			damagedMaxTorqueModifier: 'Beschädigte max Drehmoment-Modifikator',
			damagedMaxTorqueModifierDesc: 'Leistungsmultiplikator, wenn der Motor nahe an einem vollständigen Bruch liegt (bei 0 Stärke)',
			brakesDelay: 'Verzögerung beim Bremsen',
			brakesDelayDesc: 'Verzögerung beim Bremsen',
			maxDeltaAngVel: 'Maximale Winkelgeschwindigkeit Delta',
			maxDeltaAngVelDesc: 'Begrenzer für maximale Winkelbeschleunigung der Räder. Je kleiner es ist, desto langsamer beschleunigt das Auto',
			criticalDamageThreshold: 'Kritische Schadensschwelle',
			criticalDamageThresholdDesc: 'Kritische Bruchschwelle. Nach dieser Schwelle ändert sich der Kraftstoffverbrauch und die Motorleistung',
			damageCapacity: 'Schadenskapazität',
			damageCapacityDesc: 'Die Größe des zulässigen Motorschadens'
		},

		gearbox: {
			name: 'Titel',
			awdConsumptionModifier: 'AWD-Verbrauchsmodifikator',
			awdConsumptionModifierDesc: 'Änderungskoeffizient des Kraftstoffverbrauchs bei Verwendung eines Allradantriebs',
			criticalDamageThreshold: 'Kritische Schadensschwelle',
			criticalDamageThresholdDesc: 'Die Schadensschwelle, nach der das Getriebe Anzeichen eines Defekts zeigt - herausspringende Gänge und erhöhter Kraftstoffverbrauch',
			damageCapacity: 'Schadenskapazität',
			damageCapacityDesc: 'Die Größe des zulässigen Getriebeschadens',
			damagedConsumptionModifier: 'Schadensverbrauchsmodifikator',
			damagedConsumptionModifierDesc: 'Der maximale Kraftstoffverbrauchsmultiplikator, den der Verbrauch erreicht, wenn das Getriebe vollständig defekt ist',
			fuelConsumption: 'Kraftstoffverbrauch',
			fuelConsumptionDesc: 'Basiskraftstoffverbrauch durch das Getriebe',
			idleFuelConsumption: 'Leerlaufverbrauch',
			idleFuelConsumptionDesc: 'Kraftstoffverbrauchs-Multiplikator, wenn das Fahrzeug bei laufendem Motor steht',
			minBreakFreq: 'Min. Gangspringhäufigkeit',
			minBreakFreqDesc: 'Minimale Häufigkeit des Gangspringens, wenn die Festigkeit die kritische Schwelle erreicht hat',
			maxBreakFreq: 'Max. Gangspringhäufigkeit',
			maxBreakFreqDesc: 'Maximale Häufigkeit des Gangspringens, wenn sich die Festigkeit dem Nullpunkt nähert'
		},

		gearboxParams: {
			isHighGearExists: 'Hoher',
			isHighGearExistsDesc: 'Ist ein hoher Gang verfügbar',
			isLowerPlusGearExists: 'Unterer+',
			isLowerPlusGearExistsDesc: 'Ist ein unterer+ (erster) Gang verfügbar',
			isLowerGearExists: 'Unterer',
			isLowerGearExistsDesc: 'Ist ein unterer Gang verfügbar (45% der Geschwindigkeit des ersten Gangs)',
			isManualLowGear: 'Feineinstellung',
			isManualLowGearDesc: 'Ist eine genaue Einstellung verfügbar',
			isLowerMinusGearExists: 'Unterer-',
			isLowerMinusGearExistsDesc: 'Ist ein unterer- Gang verfügbar (20% der Geschwindigkeit des ersten Gangs)'
		},

		gear: {
			angVel: 'Winkelgeschwindigkeit',
			angVelDesc: 'Die maximale Winkelgeschwindigkeit des Rades bei diesem Gang',
			fuelModifier: 'Kraftstoffmodifikator',
			fuelModifierDesc: 'Kraftstoffverbrauchs-Multiplikator bei diesem Gang'
		},

		suspension: {
			wheelType: 'Radtyp',
			height: 'Höhe',
			heightDesc: 'Höhe der Aufhängung',
			strength: 'Stärke',
			strengthDesc: 'Federungssteifigkeit',
			damping: 'Dämpfung',
			dampingDesc: 'Reduzierte Geschwindigkeit und Vibrationsintensität',
			suspensionMin: 'Minimale Aufhängungshöhe',
			suspensionMinDesc: 'Minimaler Federweg (Position, die das Rad bei vollständig durchgefederter Aufhängung einnehmen kann)',
			suspensionMax: 'Maximale Aufhängungshöhe',
			suspensionMaxDesc: 'Maximaler Federweg (Position, die das Rad einnehmen kann, wenn die Aufhängung betriebsbereit ist und ihre Steifigkeit Null ist, während das Rad in der Luft hängt)',
			brokenSuspensionMax: 'Minimale Aufhängungshöhe im defekten Zustand',
			brokenSuspensionMaxDesc: 'Maximaler Federweg der defekten Aufhängung'
		},

		suspensionSet: {
			name: 'Titel',
			damageCapacity: 'Schadenskapazität',
			damageCapacityDesc: 'Die Höhe des zulässigen Schadens an der Aufhängung',
			criticalDamageThreshold: 'Kritische Schadensschwelle',
			criticalDamageThresholdDesc: 'Schwelle für kritischen Fahrwerksschaden',
			brokenWheelDamageMultiplier: 'Schadensmultiplikator bei Radbruch',
			brokenWheelDamageMultiplierDesc: 'Erhöhter Fahrwerksschaden bei einem platten Reifen'
		},

		winch: {
			name: 'Titel',
			length: 'Länge',
			lengthDesc: 'Maximale Länge des Windenseils',
			strengthMult: 'Stärke',
			isEngineIgnitionRequired: 'Arbeitet von',
			isEngineIgnitionRequiredDesc: 'Kann die Winde bei abgeschaltetem Motor arbeiten'
		},

		truckWinch: {
			winchLength: 'Länge der Winde',
			winchLengthDesc: 'Maximale Länge des Windenseils',
			strengthMult: 'Kraft der Winde'
		},

		truckWheel: {
			torque: 'Torsionsart',
			torqueDesc: 'Art des Radantriebs',
			steeringAngle: 'Drehwinkel',
			steeringAngleDesc: 'Maximaler Lenkwinkel des Rades beim Lenken',
			steeringCastor: 'Neigungswinkel',
			steeringCastorDesc: 'Neigungswinkel des Rades zur Drehrichtung',
			suspensionHeight: 'Höhe der Aufhängung',
			suspensionHeightDesc: 'Höhe der Radaufhängung',
			suspensionStrength: 'Federungssteifigkeit',
			suspensionStrengthDesc: 'Steifigkeit der Radaufhängung'
		},

		wheels: {
			damageCapacity: 'Schadenskapazität',
			radius: 'Radius',
			width: 'Breite',
			radiusRear: 'Radius des Hinterrads',
			widthRear: 'Breite des Hinterrads'
		},

		wheel: {
			mass: 'Masse',
			radius: 'Radius',
			width: 'Breite',
			damageCapacity: 'Schadenskapazität'
		},

		truckData: {
			backSteerSpeed: 'Rückstellgeschwindigkeit der Räder',
			backSteerSpeedDesc: 'Die Geschwindigkeit, mit der das Lenkrad nach dem Abbiegen in die Ausgangsposition zurückkehrt',
			diffLockType: 'Differenzialsperre',
			engineStartDelay: 'Motorstartverzögerung',
			engineStartDelayDesc: 'Verzögerung nach dem Drücken von "Motor einschalten"',
			exhaustStartTime: 'Startzeit des Abgases',
			exhaustStartTimeDesc: 'Startzeit des Abgases',
			responsiveness: 'Empfindlichkeit des Lenkers',
			responsivenessDesc: 'Lenkempfindlichkeit',
			steerSpeed: 'Geschwindigkeit lenken',
			steerSpeedDesc: 'Lenkgeschwindigkeit'
		},

		addonTruckData: {
			fuelCapacity: 'Kraftstoffkapazität',
			fuelCapacityDesc: 'Kraftstoffmenge im Addon',
			waterCapacity: 'Wasser-Kapazität',
			waterCapacityDesc: 'Wassermenge im Addon',
			repairsCapacity: 'Anzahl der Ersatzteile',
			repairsCapacityDesc: 'Anzahl der Reparaturteile im Addon',
			wheelRepairsCapacity: 'Anzahl der Räder zu reparieren',
			wheelRepairsCapacityDesc: 'Anzahl der Reparaturräder im Addon'
		},

		truckGameData: {
			country: 'Land',
			countryDesc: 'Die Region, in der das Auto zum Kauf verfügbar ist'
		},

		addonSlots: {
			quantity: 'Menge der Ladung',
			quantityDesc: 'Anzahl der Ladeschlitze'
		},

		addonSocket: {
			names: 'Addon-Namen',
			namesBlock: 'Blockierte Addons',
			defaultAddon: 'Standard-Addon'
		},

		compatibleWheels: {
			scale: 'Rad-Größe',
			type: 'Titel'
		},

		fuelTank: {
			damageCapacity: 'Schadenskapazität',
			damageCapacityDesc: 'Die Höhe des zulässigen Schadens am Benzintank'
		},

		gameData: {
			price: 'Preis',
			priceDesc: 'Der Wert des Artikels / Autos im Laden. Im Falle eines Autos sind dies lediglich die Grundkosten, die beim Kauf im Geschäft nicht die Kosten für Standardausrüstung beinhalten',
			unlockByExploration: 'Methode entsperren',
			unlockByExplorationDesc: 'Öffnet sich ein Gegenstand / ein Fahrzeug mit einer Standortsuche',
			unlockByRank: 'Level freischalten',
			unlockByRankDesc: 'Ab welchem Level der Gegenstand / das Auto freigeschaltet wird. Wird ignoriert, wenn die Freischaltung durch Erkundung gilt'
		},

		uiDesc: {
			uiDesc: 'Der Name',
			uiDescDesc: 'Beschreibung des Gegenstands',
			uiName: 'Die Beschreibung',
			uiNameDesc: 'Name des Gegenstands',
			uiIcon328x458: 'Symbol'
		},

		physicsBody: {
			mass: 'Masse',
			centerOfMassOffset: 'Versatz des Massenzentrums'
		},

		rim: {
			name: 'Titel'
		},

		tire: {
			name: 'Titel',
			mass: 'Masse',
			rearMassScale: 'Massenskalierung'
		},

		wheelFriction: {
			bodyFriction: 'Körperreibung',
			bodyFrictionDesc: 'Reibung mit dem Boden, ohne Schmutz und andere Gegenstände',
			bodyFrictionAsphalt: 'Körperreibung asphalt',
			bodyFrictionAsphaltDesc: 'Reibung mit der Straße',
			substanceFriction: 'Substanzreibung',
			substanceFrictionDesc: 'Reiben mit Schmutz',
			isIgnoreIce: 'Fahrten auf Eis',
			isIgnoreIceDesc: 'Hat das Rad einen guten Griff auf dem Eis'
		}
	}
}