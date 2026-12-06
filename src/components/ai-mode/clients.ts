import type { AiSetupDto } from '@/api/ai'

/** Готовая конфигурация MCP-клиента. */
export interface AiClientConfig {
	/** Стабильный идентификатор клиента: ключ вкладки. */
	id: 'claude' | 'cursor' | 'vscode' | 'codex'

	/** Подпись вкладки: имя клиента. */
	name: string

	/** JSON для вставки в настройки клиента. */
	json: string
}

/** Сервер в конфигурациях клиентов. */
const SERVER = 'sxmle'

/** JSON с отступами: его вставляют в настройки вручную. */
function format(config: unknown): string {
	return JSON.stringify(config, null, 2)
}

/**
 * Конфигурации MCP-клиентов из данных подключения.
 *
 * Claude Desktop, Cursor и Codex используют общий ключ `mcpServers`,
 * VS Code — `servers` с типом `stdio`. Адрес сервера задаётся путём к exe
 * и аргументом `--mcp`, который программа возвращает в `ai_setup`.
 * @param setup Данные подключения из ядра.
 * @returns Конфигурации для вкладок.
 */
export function clientConfigs(setup: AiSetupDto): AiClientConfig[] {
	const server = { command: setup.exePath, args: setup.args }

	return [
		{
			id: 'claude',
			name: 'Claude Desktop',
			json: format({ mcpServers: { [SERVER]: server } })
		},
		{
			id: 'cursor',
			name: 'Cursor',
			json: format({ mcpServers: { [SERVER]: server } })
		},
		{
			id: 'vscode',
			name: 'VS Code',
			json: format({ servers: { [SERVER]: { type: 'stdio', ...server } } })
		},
		{
			id: 'codex',
			name: 'Codex',
			json: format({ mcpServers: { [SERVER]: server } })
		}
	]
}

/** JSON для пункта меню «Скопировать конфигурацию»: вариант Claude Desktop. */
export function copyConfigJson(setup: AiSetupDto): string {
	return clientConfigs(setup)[0].json
}
