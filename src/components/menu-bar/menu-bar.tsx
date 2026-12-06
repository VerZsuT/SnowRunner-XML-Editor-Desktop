import type { PathsDto } from '@/api/bindings'
import type { RefreshResultDto } from '@/api/archive'
import {
	backupArchive,
	isArchiveChanged,
	isConflict,
	refreshArchive,
	updateArchive
} from '@/api/archive'
import { cancelOperation, describeProgress } from '@/api/operations'
import { loadPaths } from '@/api/settings'
import { openFolder, openUrl, quitApp, resetToDefaults, uninstallApp } from '@/api/system'
import { useAiMode } from '@/components/ai-mode'
import { useArchiveGuard } from '@/components/archive-guard'
import type { BackupsClient } from '@/components/backups'
import { BackupsModal } from '@/components/backups'
import { OperationProgressModal, useOperationProgress } from '@/components/operation-progress'
import { useRecovery } from '@/components/recovery'
import { useConfig } from '@/config'
import { formatString } from '@/utilities/strings'
import type { Locale } from '@/utilities/localization'
import { LOCALES, T } from '@/utilities/localization'
import { App as AntApp, Menu } from 'antd'
import type { MenuProps } from 'antd'
import { useState } from 'react'
import './menu-bar.scss'

/** Ссылки меню «Помощь». */
const LINKS = {
	/** Руководство на mod.io. */
	guide: 'https://snowrunner.mod.io/guides/snowrunner-xml-editor',

	/** Исходный код программы. */
	github: 'https://github.com/VerZsuT/SnowRunner-XML-Editor-Desktop',

	/** Видео о программе. */
	youtube: 'https://youtube.com/playlist?list=PLDwd4yUwzS2VtWCpC9X6MXm47Kv_s_mq2',

	/** Поддержка автора. */
	donation: 'https://www.donationalerts.com/r/verzsut'
}

/** Ссылка на страницу документации для AI-агентов. */
const AI_DOCS_URL = 'https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/ai-agents.html'

/** Клиент меню: подменяется в тестах. */
export interface MenuBarClient {
	/** Пути программы. */
	paths(): Promise<PathsDto>

	/** Делает бэкап архива; возвращает путь копии. */
	backup(archivePath: string): Promise<string>

	/** Перечитывает архив; отчёт несёт число файлов и признак отмены. */
	refresh(archivePath: string): Promise<RefreshResultDto>

	/** Обновляет архив; возвращает число записей. */
	update(archivePath: string): Promise<number>

	/** Открывает каталог в проводнике, создавая его при необходимости. */
	openFolder(path: string): Promise<void>

	/** Открывает ссылку в браузере. */
	openUrl(url: string): Promise<void>

	/** Сбрасывает программу к первоначальному состоянию. */
	reset(): Promise<void>

	/** Запускает деинсталлятор программы. */
	uninstall(): Promise<void>

	/** Закрывает программу. */
	quit(): Promise<void>

	/** Перезагружает интерфейс: нужен после перечитывания архива. */
	reload(): void
}

/** Клиент команд ядра. */
export const menuBarClient: MenuBarClient = {
	paths: loadPaths,
	backup: backupArchive,
	refresh: () => refreshArchive(),
	update: path => updateArchive(path, null),
	openFolder,
	openUrl,
	reset: resetToDefaults,
	uninstall: uninstallApp,
	quit: quitApp,
	reload: () => window.location.reload()
}

/** Состояние, от которого зависят доступность и обработчики пунктов. */
export interface MenuBarState {
	/** Путь к `initial.pak`: без него работа с архивом заблокирована. */
	initialPath: string | null

	/** Идёт операция с архивом. */
	busy: boolean

	/** Архив изменился или не проверен: запись в него запрещена. */
	readOnly: boolean

	/** Есть документы, которые можно восстановить после обновления игры. */
	recoveryAvailable: boolean

	/** Режим AI активен: остальные верхние пункты заблокированы. */
	aiActive: boolean

	/** Есть ожидающий запрос агента: пункт AI пульсирует. */
	aiPending: boolean

	/** MCP включён в настройках: без него режим AI недоступен. */
	mcpEnabled: boolean
}

/** Обработчики пунктов меню. */
export interface MenuBarHandlers {
	/** Открыть каталог данных или бэкапов. */
	openFolder(kind: 'files' | 'backup'): void

	/** Выполнить операцию с архивом. */
	run(action: 'backup' | 'update' | 'unpack' | 'restore'): void

	/** Открыть ссылку. */
	openLink(url: string): void

	/** Сбросить программу к первоначальному состоянию. */
	reset(): void

	/** Удалить программу. */
	uninstall(): void

	/** Закрыть программу. */
	quit(): void

	/** Открыть окно настроек. */
	onSettings?(): void

	/** Открыть окно «Что нового». */
	onWhatsNew?(): void

	/** Открыть окно восстановления параметров после обновления игры. */
	recover(): void

	/** Открыть окно «Режим AI». */
	openAi?(): void

	/** Скопировать JSON конфигурации MCP-клиента. */
	copyAiConfig?(): void
}

/** Пункты верхнего меню: состав повторяет меню 1.4.0 плюс режим AI. */
export function buildMenuItems(
	{ initialPath, busy, readOnly, recoveryAvailable, aiActive, aiPending, mcpEnabled }: MenuBarState,
	handlers: MenuBarHandlers,
	texts: Locale['menu'] = T.menu,
	aiTexts: Locale['ai'] = T.ai
): MenuProps['items'] {
	const archiveBlocked = !initialPath
	const archiveLocked = archiveBlocked || readOnly

	return [
		{
			key: 'file',
			label: texts.file,
			disabled: aiActive,
			children: [
				{
					key: 'openFiles',
					label: texts.openFiles,
					disabled: archiveBlocked,
					onClick: () => handlers.openFolder('files')
				},
				{
					key: 'updateArchive',
					label: texts.updateArchive,
					disabled: archiveLocked || busy,
					onClick: () => handlers.run('update')
				},
				{
					key: 'unpackArchive',
					label: texts.unpackArchive,
					disabled: archiveLocked || busy,
					onClick: () => handlers.run('unpack')
				},
				{ type: 'divider' },
				{ key: 'exit', label: texts.exit, onClick: handlers.quit }
			]
		},
		{
			key: 'backup',
			label: texts.backup,
			disabled: archiveBlocked || aiActive,
			children: [
				{
					key: 'openBackup',
					label: texts.openBackup,
					onClick: () => handlers.openFolder('backup')
				},
				{ type: 'divider' },
				{
					key: 'saveBackup',
					label: texts.saveBackup,
					disabled: busy,
					onClick: () => handlers.run('backup')
				},
				{
					key: 'restoreBackup',
					label: texts.restoreBackup,
					disabled: busy,
					onClick: () => handlers.run('restore')
				},
				{ type: 'divider' },
				{
					key: 'recoverPrevious',
					label: texts.recoverPrevious,
					disabled: !recoveryAvailable || readOnly || busy,
					onClick: handlers.recover
				}
			]
		},
		{
			key: 'settings',
			label: texts.settings,
			disabled: aiActive,
			children: [
				{ key: 'openSettings', label: texts.openSettings, onClick: handlers.onSettings },
				{ type: 'divider' },
				{
					key: 'resetSettings',
					label: texts.reset,
					disabled: archiveBlocked || busy,
					onClick: handlers.reset
				},
				{ key: 'uninstall', label: texts.uninstall, onClick: handlers.uninstall }
			]
		},
		{
			key: 'ai',
			label: aiTexts.menu,
			className: aiPending ? 'menu-bar-ai-pending' : undefined,
			children: [
				{
					key: 'aiMode',
					label: aiActive ? `${aiTexts.mode} — ${aiTexts.statusWrite}` : aiTexts.mode,
					onClick: handlers.openAi
				},
				{
					key: 'aiCopy',
					label: aiTexts.copyConfig,
					onClick: handlers.copyAiConfig
				},
				...(mcpEnabled
					? []
					: [{ key: 'aiDisabled', label: aiTexts.mcpOffHint, disabled: true }]),
				{ type: 'divider' as const },
				{ key: 'aiDocs', label: aiTexts.docs, onClick: () => handlers.openLink(AI_DOCS_URL) }
			]
		},
		{
			key: 'help',
			label: texts.help,
			disabled: aiActive,
			children: [
				{ key: 'version', label: texts.version, onClick: handlers.onWhatsNew },
				{ type: 'divider' },
				{ key: 'howToUse', label: texts.howToUse, onClick: () => handlers.openLink(LINKS.guide) },
				{ key: 'github', label: texts.github, onClick: () => handlers.openLink(LINKS.github) },
				{ key: 'youtube', label: texts.youtube, onClick: () => handlers.openLink(LINKS.youtube) },
				{ key: 'support', label: texts.support, onClick: () => handlers.openLink(LINKS.donation) }
			]
		}
	]
}

/** Параметры верхнего меню. */
export interface MenuBarProps {
	/** Открыть окно настроек. */
	onSettings?(): void

	/** Открыть окно «Что нового». */
	onWhatsNew?(): void

	/** Клиент команд: подменяется в тестах. */
	client?: MenuBarClient

	/** Клиент окна копий архива: подменяется в тестах. */
	backupsClient?: BackupsClient
}

/** Верхнее меню программы: файлы, бэкап, настройки и помощь. */
export function MenuBar({
	onSettings,
	onWhatsNew,
	client = menuBarClient,
	backupsClient
}: MenuBarProps) {
	const { message, modal } = AntApp.useApp()
	const config = useConfig()
	const { readOnly, reportChanged } = useArchiveGuard()
	const ai = useAiMode()
	const { available: recoveryAvailable, open: openRecovery } = useRecovery()
	// Меню читает тексты из состояния: смена языка в настройках видна сразу.
	const texts = LOCALES[config.lang].menu
	const aiTexts = LOCALES[config.lang].ai
	const setupTexts = LOCALES[config.lang].setup
	const operations = LOCALES[config.lang].operations
	const progress = useOperationProgress(['updateArchive', 'unpack', 'refresh'])
	const [busy, setBusy] = useState(false)
	const [running, setRunning] = useState<{ title: string, cancellable: boolean } | null>(null)
	const [backupsOpen, setBackupsOpen] = useState(false)
	const [openKeys, setOpenKeys] = useState<string[]>([])
	const initialPath = config.initialPath

	async function openFolder(kind: 'files' | 'backup') {
		try {
			const paths = await client.paths()

			await client.openFolder(kind === 'files' ? paths.mainTemp : paths.backupFolder)
		} catch (reason) {
			message.error(toMessage(reason))
		}
	}

	async function run(action: 'backup' | 'update' | 'unpack' | 'restore') {
		if (!initialPath) {
			return
		}

		// «Восстановить» показывает список копий: архив заменится только после выбора.
		if (action === 'restore') {
			setBackupsOpen(true)

			return
		}

		if (busy) {
			return
		}

		setBusy(true)
		progress.reset()
		setRunning({
			title: action === 'update' ? operations.update : operations.unpack,
			cancellable: action !== 'update'
		})

		try {
			if (action === 'backup') {
				message.success(formatString(setupTexts.backedUp, await client.backup(initialPath)))
			} else if (action === 'update') {
				message.success(formatString(setupTexts.updated, String(await client.update(initialPath))))
			} else {
				await client.backup(initialPath)

				const result = await client.refresh(initialPath)

				// Отмена оставляет архив прежним: сообщение важнее перезагрузки
				// и «распаковано файлов: 0».
				if (result.cancelled) {
					message.info(operations.cancelled)
				} else {
					message.success(formatString(setupTexts.unpacked, String(result.files)))
					client.reload()
				}
			}
		} catch (reason) {
			if (isArchiveChanged(reason)) {
				reportChanged()
			} else if (isConflict(reason)) {
				message.warning(operations.busy)
			} else {
				message.error(toMessage(reason))
			}
		} finally {
			setRunning(null)
			setBusy(false)
		}
	}

	function openLink(url: string) {
		void client.openUrl(url).catch(reason => message.error(toMessage(reason)))
	}

	function quit() {
		void client.quit().catch(reason => message.error(toMessage(reason)))
	}

	function reset() {
		modal.confirm({
			title: texts.reset,
			content: texts.resetConfirm,
			okText: texts.reset,
			cancelText: setupTexts.cancel,
			okButtonProps: { danger: true },
			onOk: () => client.reset().catch(reason => message.error(toMessage(reason)))
		})
	}

	function uninstall() {
		modal.confirm({
			title: texts.uninstall,
			content: texts.uninstallConfirm,
			okText: texts.uninstall,
			cancelText: setupTexts.cancel,
			okButtonProps: { danger: true },
			onOk: () => client.uninstall().catch(reason => message.error(toMessage(reason)))
		})
	}

	const items = buildMenuItems({
		initialPath,
		busy,
		readOnly,
		recoveryAvailable,
		aiActive: ai.status?.active ?? false,
		aiPending: ai.status !== null && ai.status.pending !== null,
		mcpEnabled: ai.status?.mcpEnabled ?? true
	}, {
		openFolder: kind => void openFolder(kind),
		run: action => void run(action),
		openLink,
		quit,
		reset,
		uninstall,
		recover: openRecovery,
		onSettings,
		onWhatsNew,
		openAi: ai.openModal,
		copyAiConfig: ai.copyConfig
	}, texts, aiTexts)

	return (
		<>
			<Menu
				className="menu-bar"
				mode="horizontal"
				selectable={false}
				triggerSubMenuAction="click"
				openKeys={openKeys}
				onOpenChange={keys => setOpenKeys(keys)}
				items={items}
			/>
			{running !== null && (
				<OperationProgressModal
					open
					title={running.title}
					progress={progress.progress}
					cancellable={running.cancellable}
					cancelText={operations.cancel}
					onCancel={() => void cancelOperation().catch(() => false)}
					text={progress.progress
						? describeProgress(progress.progress, operations)
						: operations.archive}
				/>
			)}
			{backupsOpen && (
				<BackupsModal
					open
					archivePath={initialPath}
					onClose={() => setBackupsOpen(false)}
					client={backupsClient}
				/>
			)}
		</>
	)
}

/** Текст ошибки. */
function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}
