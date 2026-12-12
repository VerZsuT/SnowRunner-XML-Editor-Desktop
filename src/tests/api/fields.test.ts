import type { AttrDescriptor, AttrKind, Field, FieldValue } from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { DocumentSession } from '@/api/documents'
import { fieldValue, writeField } from '@/api/fields'
import { describe, expect, it, vi } from 'vitest'

/** Дескриптор поля. */
function descriptor(name = 'Field', attrType: AttrKind = 'string'): AttrDescriptor {
	return {
		name,
		selector: '/Truck/TruckData',
		attrType,
		label: null,
		desc: null,
		limit: null,
		step: null,
		areas: null,
		options: null
	}
}

/** Поле с значением и значением по умолчанию. */
function field<T>(value: T | null, defaultValue: T | null = null): Field<T> {
	return { value, defaultValue, descriptor: descriptor() }
}

/** Клиент с одним методом setField. */
function client() {
	const setField = vi.fn(async () => ({ docId: 'doc-1', revision: 1, selector: '/Truck/TruckData', value: null, dirty: true }))

	return { client: { setField } as unknown as DocumentClient, setField }
}

/** Открытая сессия документа поверх подставного клиента. */
function session(documentClient: DocumentClient): DocumentSession {
	return new DocumentSession(
		{
			docId: 'doc-1',
			kind: 'truck',
			name: 'truck',
			path: 'truck.xml',
			archiveName: 'truck.xml',
			dlc: null,
			modName: null,
			revision: 0,
			dirty: false
		},
		documentClient
	)
}

/** Записывает значение поля с дескриптором указанного типа. */
async function write(attrType: AttrKind, value: unknown) {
	const documentClient = client()
	const document = session(documentClient.client)
	const attr = descriptor('Field', attrType)

	await writeField(document, { value: null, defaultValue: null, descriptor: attr }, value)

	const [, , , dto] = documentClient.setField.mock.calls.at(-1) as unknown as [string, number, AttrDescriptor, FieldValue]

	return dto
}

describe('поля документа', () => {
	it('берёт значение по умолчанию, если значения нет', () => {
		expect(fieldValue(field<number>(null, 5))).toBe(5)
		expect(fieldValue(field<number>(7, 5))).toBe(7)
	})
})

describe('запись значения поля', () => {
	it('пишет число для integer и float', async () => {
		expect(await write('integer', 210)).toEqual({ kind: 'number', value: 210 })
		expect(await write('float', 1.5)).toEqual({ kind: 'number', value: 1.5 })
	})

	it('пишет логическое значение', async () => {
		expect(await write('boolean', true)).toEqual({ kind: 'bool', value: true })
		expect(await write('boolean', false)).toEqual({ kind: 'bool', value: false })
	})

	it('передаёт позицию координатами', async () => {
		expect(await write('position', { x: 1.5, y: 2, z: -3 })).toEqual({
			kind: 'position',
			value: { x: 1.5, y: 2, z: -3 }
		})
	})

	it('заполняет отсутствующие координаты нулями', async () => {
		expect(await write('position', { x: null, y: null, z: null })).toEqual({
			kind: 'position',
			value: { x: 0, y: 0, z: 0 }
		})
	})

	it('передаёт список строк', async () => {
		expect(await write('stringArray', ['RU', 'US'])).toEqual({ kind: 'list', value: ['RU', 'US'] })
	})

	it('передаёт строку без форматирования XML', async () => {
		expect(await write('string', 'A & B')).toEqual({ kind: 'string', value: 'A & B' })
	})

	it('удаляет атрибут при null и undefined', async () => {
		expect(await write('string', null)).toEqual({ kind: 'null' })
		expect(await write('integer', undefined)).toEqual({ kind: 'null' })
	})

	it('зовёт setField с дескриптором и актуальной версией', async () => {
		const documentClient = client()
		const document = session(documentClient.client)
		const attr = descriptor('FuelCapacity', 'integer')

		await document.setField(attr, { kind: 'number', value: 210 })

		expect(documentClient.setField).toHaveBeenCalledWith('doc-1', 0, attr, { kind: 'number', value: 210 })
		expect(document.revision).toBe(1)
		expect(document.dirty).toBe(true)
	})
})
