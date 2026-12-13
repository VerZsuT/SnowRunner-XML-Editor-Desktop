import type { Config, DocumentInfo, LegacyCandidateDto, PathsDto, SwitchModeDto } from '@/api/bindings'
import { documentClient } from '@/api/documents'
import { legacyScan } from '@/api/legacy'
import {
	isElevated,
	loadConfig,
	loadPaths,
	relaunchAsAdmin,
	restartApp,
	saveConfig,
	switchDataMode
} from '@/api/settings'
import { quitApp } from '@/api/system'

/** Клиент окна настроек: подменяется в тестах. */
export interface SettingsClient {
	/** Текущая конфигурация. */
	config(): Promise<Config>

	/** Сохраняет конфигурацию. */
	saveConfig(config: Config): Promise<Config>

	/** Пути программы: нужны для переключателя портативного режима. */
	paths(): Promise<PathsDto>

	/** Переключает режим хранения данных. */
	switchMode(portable: boolean): Promise<SwitchModeDto>

	/** Перезапускает программу. */
	restart(): Promise<void>

	/** Запущена ли программа с правами администратора. */
	elevated(): Promise<boolean>

	/** Запускает копию с правами администратора; `true` — текущему окну пора закрыться. */
	relaunchAsAdmin(): Promise<boolean>

	/** Закрывает программу: нужно после запуска копии с правами администратора. */
	quit(): Promise<void>

	/** Документы с несохранёнными правками: перед импортом их нужно сохранить. */
	dirty(): Promise<DocumentInfo[]>

	/** Найденные каталоги данных 1.4.0. */
	scan(): Promise<LegacyCandidateDto[]>

	/** Перезагружает интерфейс: нужен после смены языка. */
	reload(): void
}

/** Клиент команд ядра. */
export const settingsClient: SettingsClient = {
	config: loadConfig,
	saveConfig,
	paths: loadPaths,
	switchMode: switchDataMode,
	restart: restartApp,
	elevated: isElevated,
	relaunchAsAdmin,
	quit: quitApp,
	dirty: () => documentClient.dirty(),
	scan: legacyScan,
	reload: () => window.location.reload()
}
