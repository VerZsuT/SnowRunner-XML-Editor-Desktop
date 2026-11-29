import type { BackupDto, RestoreResultDto } from '@/api/archive'
import { backupsList, restoreBackup } from '@/api/archive'

/** Клиент окна копий архива: подменяется в тестах. */
export interface BackupsClient {
	/** Копии архива в каталоге данных, новые сверху. */
	list(): Promise<BackupDto[]>

	/** Восстанавливает копию и перечитывает архив. */
	restore(archivePath: string, name: string): Promise<RestoreResultDto>

	/** Перезагружает интерфейс после восстановления. */
	reload(): void
}

/** Клиент команд ядра. */
export const backupsClient: BackupsClient = {
	list: backupsList,
	restore: restoreBackup,
	reload: () => window.location.reload()
}
