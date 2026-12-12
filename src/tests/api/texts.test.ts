import { registerConfig } from '@/config'
import { fieldText, optionText, texts } from '@/pages/editor/texts'
import { beforeEach, describe, expect, it } from 'vitest'

describe('локализация редактора', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('находит подпись поля по ключу из Rust', () => {
		expect(fieldText('truckData.backSteerSpeed')).toBe('Скорость возврата колёс')
		expect(fieldText('gameData.price')).toBe('Цена')
		expect(fieldText('engine.torque')).toBe('Крутящий момент')
	})

	it('берёт подписи новых полей из словарей', () => {
		expect(fieldText('wheels.damageCapacity')).toBe('Прочность')
		expect(fieldText('wheels.radius')).toBe('Радиус')
		expect(fieldText('wheels.width')).toBe('Ширина')
		expect(fieldText('wheels.radiusRear')).toBe('Радиус заднего колеса')
		expect(fieldText('wheels.widthRear')).toBe('Ширина заднего колеса')
		expect(fieldText('wheel.mass')).toBe('Масса')
		expect(fieldText('wheel.radius')).toBe('Радиус')
		expect(fieldText('wheel.width')).toBe('Ширина')
		expect(fieldText('wheel.damageCapacity')).toBe('Прочность')
		expect(fieldText('addonSocket.names')).toBe('Имена аддонов')
		expect(fieldText('addonSocket.namesBlock')).toBe('Блокируемые аддоны')
		expect(fieldText('addonSockets.defaultAddon')).toBe('Аддон по умолчанию')
		expect(fieldText('truckWheel.steeringCastor')).toBe('Угол наклона')
		expect(fieldText('gearbox.minBreakFreq')).toBe('Мин. частота вылета')
		expect(fieldText('gearbox.maxBreakFreq')).toBe('Макс. частота вылета')
		expect(fieldText('suspension.wheelType')).toBe('Тип колеса')
		expect(fieldText('suspensionSet.brokenWheelDamageMultiplier')).toBe('Множитель урона при поломке')
		expect(fieldText('tire.mass')).toBe('Масса')
		expect(fieldText('tire.rearMassScale')).toBe('Скейл массы')
		expect(fieldText('uiDesc.uiIcon328x458')).toBe('Иконка')
	})

	it('подставляет читаемый ключ для неизвестного поля', () => {
		expect(fieldText('unknown.someValue')).toBe('SomeValue')
		expect(fieldText(null)).toBe('')
		expect(fieldText(undefined)).toBe('')
	})

	it('переводит значения перечислений', () => {
		expect(optionText('truckData.diffLockType', 'Always')).toBe('Всегда включена')
		expect(optionText('truckGameData.country', 'RU')).toBe('Россия')
		expect(optionText('truckGameData.country', 'WA')).toBe('Северная Америка')
		expect(optionText('truckGameData.country', 'CE')).toBe('Центральная Европа')
		expect(optionText('truckGameData.country', 'XX')).toBe('XX')
		expect(optionText(null, 'raw')).toBe('raw')
	})

	it('называет поле региона, а не страны', () => {
		expect(fieldText('truckGameData.country')).toBe('Регион')
	})

	it('отдаёт тексты экрана', () => {
		expect(texts.unlock).toBe('Разблокировка')
		expect(texts.saved).toBe('Сохранено')
	})
})
