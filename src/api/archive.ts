import type {
	ArchiveState,
	ArchiveStatusDto,
	BackupDto,
	RefreshResultDto,
	RestoreResultDto,
	UnpackResultDto
} from './bindings'
import { commands, events } from './bindings'
import { CommandFailure, call } from './invoke'

export type {
	ArchiveState,
	ArchiveStatusDto,
	BackupDto,
	RefreshResultDto,
	RestoreResultDto,
	UnpackResultDto
}

/** Распаковывает игровые файлы из `initial.pak`. */
export async function unpackInitial(archivePath: string): Promise<UnpackResultDto> {
	return call(commands.unpackInitial(archivePath))
}

/** Ищет `initial.pak` в выбранном каталоге игры; `null` — архив не найден. */
export async function findInitial(folder: string): Promise<string | null> {
	return call(commands.findInitial(folder))
}

/** Делает датированную копию архива; возвращает путь к копии. */
export async function backupArchive(archivePath: string): Promise<string> {
	return call(commands.backupArchive(archivePath))
}

/** Копии архива в каталоге данных, новые сверху. */
export async function backupsList(): Promise<BackupDto[]> {
	return call(commands.backupsList())
}

/** Обновляет архив файлами из каталога данных; возвращает число записей. */
export async function updateArchive(archivePath: string, modName: string | null = null): Promise<number> {
	const result = await call(commands.updateArchive(archivePath, modName))

	return result.changed.length + result.added.length
}

/** Восстанавливает выбранную копию архива и сразу перечитывает архив. */
export async function restoreBackup(archivePath: string, name: string): Promise<RestoreResultDto> {
	return call(commands.restoreBackup(archivePath, name))
}

/** Состояние архива относительно сохранённого отпечатка. */
export async function archiveStatus(): Promise<ArchiveStatusDto> {
	return call(commands.archiveStatus())
}

/** Перечитывает архив, сохраняя прежнюю распаковку в `backups/previous_initial`. */
export async function refreshArchive(): Promise<RefreshResultDto> {
	return call(commands.refreshArchive())
}

/** Подписывает на изменение состояния архива. */
export function onArchiveStatusChanged(
	handler: (state: ArchiveState) => void
): Promise<() => void> {
	return events.archiveStatusChanged.listen(event => handler(event.payload.state))
}

/** Ошибка означает, что архив изменился и запись в него запрещена. */
export function isArchiveChanged(reason: unknown): boolean {
	return reason instanceof CommandFailure && reason.code === 'archiveChanged'
}

/** Ошибка означает несохранённые документы или занятую операцию. */
export function isConflict(reason: unknown): boolean {
	return reason instanceof CommandFailure && reason.code === 'conflict'
}
