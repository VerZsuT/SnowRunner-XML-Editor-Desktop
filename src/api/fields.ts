/**
 * Значение поля документа для команды `set_field`.
 *
 * Форматирование значения в текст XML живёт в Rust (`game::value::format`):
 * интерфейс передаёт типизированное значение, а не готовую строку атрибута.
 * Тот же DTO принимает MCP-инструмент `sxmle_set_fields`, поэтому формат один.
 */

import type { AttrDescriptor, Field, FieldValue, MutationResult, Position } from './bindings'
import type { DocumentSession } from './documents'

/** Значение, которое интерфейс передаёт на запись. */
export type FieldInput = string | number | boolean | Position | string[] | null

/** Отображаемое значение поля: значение документа или значение по умолчанию. */
export function fieldValue<T>(field: Field<T>): T | null {
	return field.value ?? field.defaultValue
}

/** Строит типизированное значение по типу атрибута из дескриптора поля. */
export function fieldValueDto(descriptor: AttrDescriptor, value: unknown): FieldValue {
	if (value === null || value === undefined) {
		return { kind: 'null' }
	}

	switch (descriptor.attrType) {
		case 'boolean':
			return { kind: 'bool', value: value === true || value === 'true' }
		case 'integer':
		case 'float':
			return { kind: 'number', value: Number(value) }
		case 'position': {
			const position = typeof value === 'object' ? value as Partial<Position> : {}

			return {
				kind: 'position',
				value: { x: position.x ?? 0, y: position.y ?? 0, z: position.z ?? 0 }
			}
		}
		case 'stringArray':
			return { kind: 'list', value: Array.isArray(value) ? value.map(String) : [String(value)] }
		default:
			return { kind: 'string', value: String(value) }
	}
}

/** Записывает значение поля в документ. */
export function writeField(session: DocumentSession, field: Field<unknown>, value: unknown): Promise<MutationResult> {
	return session.setField(field.descriptor, fieldValueDto(field.descriptor, value))
}
