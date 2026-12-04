import type { BaseUiDesc, GameTexts, Truck } from '@/api/bindings'
import { gameName, socketNames, wheelNames } from '@/pages/editor/components/related'
import { describe, expect, it } from 'vitest'

/** Поле-строка сокета. */
function socket(value: string | null, defaultValue: string | null = null) {
	return {
		value,
		defaultValue,
		descriptor: {
			name: 'Type',
			selector: '/Truck/TruckData/EngineSocket',
			attrType: 'string' as const,
			label: null,
			desc: null,
			limit: null,
			step: null,
			areas: null,
			options: null
		}
	}
}

/** Трак с наборами колёс. */
function truck(types: Array<string | null>): Truck {
	return {
		fileType: socket('Truck'),
		truckData: {
			compatibleWheels: types.map(type => ({ type: socket(type), scale: socket('1') }))
		},
		gameData: null
	} as unknown as Truck
}

describe('socketNames', () => {
	it('разбирает список файлов сокета', () => {
		expect(socketNames(socket('engines_a, engines_b'))).toEqual(['engines_a', 'engines_b'])
	})

	it('пропускает пустые имена', () => {
		expect(socketNames(socket(' , '))).toEqual([])
		expect(socketNames(socket(null))).toEqual([])
		expect(socketNames(undefined)).toEqual([])
	})

	it('использует значение по умолчанию', () => {
		expect(socketNames(socket(null, 'engines'))).toEqual(['engines'])
	})
})

describe('wheelNames', () => {
	it('собирает уникальные имена наборов', () => {
		expect(wheelNames(truck(['wheels_a', 'wheels_b', 'wheels_a', null]))).toEqual(['wheels_a', 'wheels_b'])
	})

	it('возвращает пустой список без совместимых колёс', () => {
		expect(wheelNames(truck([]))).toEqual([])
	})
})

/** Игровые данные с блоком `UiDesc`. */
function gameData(uiName: string | null) {
	return { uiDesc: { uiName: socket(uiName), uiDesc: socket(null) } as unknown as BaseUiDesc }
}

/** Переводы игры и модов. */
const texts: GameTexts = {
	main: { ui_winch: 'Игра' },
	mods: { my_mod: { ui_winch: 'Мод', ui_literal_key: 'Из мода' } }
}

describe('gameName', () => {
	it('переводит ключ UiName из строк мода', () => {
		expect(gameName(gameData('ui_literal_key'), texts, 'my_mod', 'Лебёдка')).toBe('Из мода')
	})

	it('переводит ключ UiName из строк игры без мода', () => {
		expect(gameName(gameData('ui_winch'), texts, null, 'Лебёдка')).toBe('Игра')
	})

	it('показывает литеральный UiName мода, если ключа нет', () => {
		expect(gameName(gameData('Extreme pow'), texts, 'my_mod', 'Лебёдка')).toBe('Extreme pow')
	})

	it('показывает подпись группы без UiName', () => {
		expect(gameName(gameData(null), texts, 'my_mod', 'Лебёдка')).toBe('Лебёдка')
		expect(gameName(gameData('  '), texts, null, 'Лебёдка')).toBe('Лебёдка')
		expect(gameName(null, texts, null, 'Лебёдка')).toBe('Лебёдка')
	})
})
