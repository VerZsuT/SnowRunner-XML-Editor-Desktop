import type { OperationProgress } from '@/api/operations'
import { cancelOperation, onOperationProgress } from '@/api/operations'

/** Клиент прогресса операций: подменяется в тестах. */
export interface OperationClient {
	/** Подписка на прогресс длительных операций. */
	subscribe(handler: (progress: OperationProgress) => void): Promise<() => void>

	/** Отмена идущей операции; `false` — отменять нечего. */
	cancel(): Promise<boolean>
}

/** Клиент команд ядра. */
export const operationClient: OperationClient = {
	subscribe: onOperationProgress,
	cancel: cancelOperation
}
