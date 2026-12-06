import type { ActionResetReport, DefaultsReport, EpfScope, Truck } from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { DocumentSession, documentClient } from '@/api/documents'
import { loadAddons } from '@/api/addons'
import { hasModelActions } from '@/pages/editor/components/actions'
import { loadRelated } from '@/pages/editor/components/related'
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog'

/** Файл, над которым выполняется действие списка. */
export interface VehicleTarget {
	/** Имя файла без расширения. */
	name: string

	/** Вид документа. */
	kind: 'truck' | 'trailer'

	/** Мод, из которого взят файл. */
	modName: string | null
}

/** Итог полного сброса файла из списка: значения, действия и право снять метку. */
export interface ResetSummary {
	/** Сколько полей сброшено суммарно (основной файл, связанные документы, аддоны). */
	changed: number

	/** Основной файл есть в выгрузке и действия возвращены полностью: метку можно снять. */
	canUnmark: boolean

	/** В основном файле есть значения по умолчанию. */
	hasDefaults: boolean

	/** Возвращено действий (краны, прицепы, «Банан бандита»). */
	actionsChanged: number

	/** Действий не удалось вернуть. */
	actionsSkipped: number
}

/** Действия контекстного меню списка. */
export interface VehicleActions {
	/** Экспортирует параметры в `.epf`; `null` — пользователь отменил выбор файла. */
	export(target: VehicleTarget, scope: EpfScope): Promise<number | null>

	/** Импортирует параметры из `.epf` и записывает файл; `null` — отмена. */
	import(target: VehicleTarget, scope: EpfScope, onStart?: () => void): Promise<number | null>

	/** Сбрасывает параметры файла, связанные документы, аддоны и действия и записывает их. */
	reset(target: VehicleTarget): Promise<ResetSummary>
}

/**
 * Открывает документ на время действия: сессия не нужна списку после возврата.
 * @param target Файл списка.
 * @param client Клиент команд.
 * @returns Сессия документа.
 */
function open(target: VehicleTarget, client: DocumentClient): Promise<DocumentSession> {
	return DocumentSession.open(target.kind, target.name, client, target.modName)
}

/** Действия через ядро: файл меняется на диске только импортом и сбросом. */
export function createVehicleActions(client: DocumentClient = documentClient): VehicleActions {
	return {
		async export(target, scope) {
			const path = await saveDialog({
				defaultPath: `${target.name}.epf`,
				filters: [{ name: 'EPF', extensions: ['epf'] }]
			})

			if (!path) {
				return null
			}

			const session = await open(target, client)

			try {
				return (await session.exportEpf(path, scope)).attributes
			} finally {
				await session.close(true).catch(() => false)
			}
		},

		async import(target, scope, onStart) {
			const path = await openDialog({
				multiple: false,
				directory: false,
				filters: [{ name: 'EPF', extensions: ['epf'] }]
			})

			if (typeof path !== 'string') {
				return null
			}

			// Диалог выбора закрыт: можно показывать ход записи.
			onStart?.()

			const session = await open(target, client)

			try {
				// `save = true`: команда сама записывает весь граф и пересобирает архив.
				const report = await session.importEpf(path, scope, true)

				return report.attributes
			} finally {
				await session.close(true).catch(() => false)
			}
		},

		async reset(target) {
			const main = await open(target, client)
			const opened: DocumentSession[] = [main]

			try {
				// Полный сброс повторяет редактор: основной файл, связанные
				// документы, все устанавливаемые аддоны и действия трака.
				const truck = await main.readTruck()
				const related = await loadRelated(client, truck, main.modName)

				opened.push(...related.map(item => item.session))

				let actions: ActionResetReport | null = null

				if (target.kind === 'truck') {
					actions = await main.resetActions()
				}

				const documents: DefaultsReport[] = [await main.resetDefaults()]

				for (const item of related) {
					documents.push(await item.session.resetDefaults())
				}

				const addons: DefaultsReport[] = []
				const installed = (await loadAddons(main.name, main.modName))
					.filter(addon => addon.installed)

				for (const addon of installed) {
					try {
						const session = await DocumentSession.openAt(addon.path, client)

						opened.push(session)
						addons.push(await session.resetDefaults())
					} catch {
						// Ошибка открытия одного аддона не отменяет остальные.
					}
				}

				// Сброс записывается сразу: список не показывает несохранённую звёздочку.
				const changed = documents.reduce((sum, report) => sum + report.changed, 0)
					+ addons.reduce((sum, report) => sum + report.changed, 0)
					+ (actions?.changed ?? 0)

				if (changed > 0) {
					await client.saveAll(true)
				}

				return summarize(documents, addons, actions, truck, target.kind)
			} finally {
				await Promise.all(opened.map(session => session.close(true).catch(() => false)))
			}
		}
	}
}

/** Собирает итог сброса: число полей, право снять метку и счётчики действий. */
function summarize(
	documents: DefaultsReport[],
	addons: DefaultsReport[],
	actions: ActionResetReport | null,
	truck: Truck,
	kind: VehicleTarget['kind']
): ResetSummary {
	const reports = [...documents, ...addons]
	const changed = reports.reduce((sum, report) => sum + report.changed, 0)
	const main = documents[0]
	const actionsDone = actions !== null
		&& (actions.hasBaseline && actions.skipped.length === 0 || !hasModelActions(truck))
	const canUnmark = main.authoritative && (kind === 'trailer' || actionsDone)

	return {
		changed,
		canUnmark,
		hasDefaults: main.total > 0,
		actionsChanged: actions?.changed ?? 0,
		actionsSkipped: actions?.skipped.length ?? 0
	}
}

/** Действия по умолчанию. */
export const vehicleActions = createVehicleActions()
