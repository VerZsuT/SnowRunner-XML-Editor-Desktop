import type { Field } from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { DocumentSession } from '@/api/documents'
import type { DefaultsStore } from '@/pages/editor/components/defaults'
import { DefaultsProvider, canonicalSelector, useFieldDefault } from '@/pages/editor/components/defaults'
import { renderHook } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it } from 'vitest'

/** Поле модели с дескриптором канонического вида. */
function field(selector: string, name: string, defaultValue: unknown = null): Field<unknown> {
	return {
		value: null,
		defaultValue,
		descriptor: {
			name,
			selector,
			attrType: 'integer',
			label: null,
			desc: null,
			limit: null,
			step: null,
			areas: null,
			options: null
		}
	}
}

/** Сессия документа без обращений к ядру. */
function session(): DocumentSession {
	return new DocumentSession(
		{
			docId: 'doc-1',
			kind: 'engines',
			name: 'engines',
			path: 'engines.xml',
			archiveName: '[media]\\classes\\engines\\engines.xml',
			dlc: null,
			modName: null,
			revision: 0,
			dirty: false
		},
		{} as DocumentClient
	)
}

/** Обёртка с выгрузкой значений. */
function provider(values: DefaultsStore) {
	return function Wrapper({ children }: { children: ReactNode }) {
		return <DefaultsProvider values={values}>{children}</DefaultsProvider>
	}
}

describe('canonicalSelector', () => {
	it('убирает индекс первого элемента', () => {
		expect(canonicalSelector('/EngineVariants/Engine[0]')).toBe('/EngineVariants/Engine')
		expect(canonicalSelector('/A[0]/B[0]/C')).toBe('/A/B/C')
	})

	it('не трогает ненулевые индексы', () => {
		expect(canonicalSelector('/Truck/TruckData/Wheels/Wheel[1]')).toBe('/Truck/TruckData/Wheels/Wheel[1]')
	})
})

describe('useFieldDefault', () => {
	it('берёт значение выгрузки для первого элемента списка', () => {
		const values: DefaultsStore = {
			'doc-1': { '/EngineVariants/Engine': { Torque: '70000' } }
		}
		const { result } = renderHook(
			() => useFieldDefault(session(), field('/EngineVariants/Engine[0]', 'Torque')),
			{ wrapper: provider(values) }
		)

		expect(result.current).toBe(70000)
	})

	it('падает на значение дескриптора, если выгрузки нет', () => {
		const values: DefaultsStore = { 'doc-1': {} }
		const { result } = renderHook(
			() => useFieldDefault(session(), field('/EngineVariants/Engine[1]', 'Torque', 500)),
			{ wrapper: provider(values) }
		)

		expect(result.current).toBe(500)
	})
})
