import { createContext, useContext } from 'react'
import type { ReactNode } from 'react'

/** Перечитывает модель открытого документа после успешной правки. */
export type RefreshDocument = (docId: string) => Promise<void>

const DocumentRefreshContext = createContext<RefreshDocument | null>(null)

/** Передаёт полям способ обновить модель документа. */
export function DocumentRefreshProvider({ value, children }: {
	value: RefreshDocument
	children?: ReactNode
}) {
	return <DocumentRefreshContext.Provider value={value}>{children}</DocumentRefreshContext.Provider>
}

/** Перечитывает модель; null — редактор не подключил обновление (тесты, отдельные поля). */
export function useDocumentRefresh(): RefreshDocument | null {
	return useContext(DocumentRefreshContext)
}
