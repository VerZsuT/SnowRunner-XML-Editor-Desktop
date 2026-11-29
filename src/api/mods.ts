import type { ModCandidate, ModEntry, SyncModsResultDto } from './bindings'
import { commands } from './bindings'
import { call } from './invoke'

export type { SyncModsResultDto }

/** Установленные моды. */
export async function listMods(): Promise<ModEntry[]> {
	return commands.listMods()
}

/** Моды, найденные по стандартному пути SnowRunner. */
export async function findMods(): Promise<ModCandidate[]> {
	return commands.findMods()
}

/** Добавляет `.pak` моду: распаковывает файлы игры и сохраняет запись. */
export async function addMod(path: string): Promise<ModEntry[]> {
	return call(commands.addMod(path))
}

/** Убирает мод из списка и удаляет его распакованные файлы. */
export async function removeMod(name: string): Promise<ModEntry[]> {
	return call(commands.removeMod(name))
}

/** Пересобирает распакованные файлы модов; `cancelled` — прервано пользователем. */
export async function syncMods(): Promise<SyncModsResultDto> {
	return call(commands.syncMods())
}

/**
 * PNG-превью мода из `ui/textures` как `data:`-ссылка.
 * @param modName Имя мода.
 * @param texture Имя иконки из `UiIcon328x458`.
 * @returns `data:`-ссылка или `null`, если картинки нет.
 */
export async function modPreview(modName: string, texture: string): Promise<string | null> {
	return call(commands.modPreview(modName, texture))
}
