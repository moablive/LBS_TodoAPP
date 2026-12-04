# Módulo financeiro (ex-MoneyAPP) dentro do TodoAPP

Porte (04/12/2026) do back-end Rust do MoneyAPP para o back-end do TodoAPP: uma URL só, login único (LoginHUB app 4).
O contrato JSON das rotas é o mesmo do MoneyAPP (camelCase, `numeric` como string onde era string, datas em ISO com `Z`);
mudam o prefixo e o dono dos dados.

## Onde está o quê
| Caminho | Conteúdo |
|---|---|
| `src/money/routes/*.rs` | uma rota = um arquivo (accounts, categories, transactions, loans, investments, subscriptions, dashboard, empresas, shares, voice_entries, calendar, agente, perfil, users, auth, clientes, bot) |
| `src/money/services/*.rs` | saldo (`ledger`), validação de lançamento (`transacoes`), investimentos, categorias padrão, datas |
| `src/money/auth.rs` | usuário do TodoAPP (`crate::auth`) + consumidores de serviço (Conselho Financeiro, OmegaShell, `internal`) |
| `src/money/config.rs` | variáveis só do financeiro (ver abaixo) |
| `migrations/0010_money.sql` | tabelas e tipos `money_*` |
| `scripts/money-migrar-dados.{sh,sql}` | cópia dos dados do banco `moneyapp` para o `todoapp` |

## Rotas (montadas em `src/routes/mod.rs`)
- `/api/money/<recurso>`: sessão do TodoAPP (Bearer do LoginHUB app 4) — ou consumidor de serviço onde o MoneyAPP aceitava.
- `/api/money/public/shares/{token}/...` e `/api/money/public/clientes`: sem autenticação (token do link + senha; formulário `/assine`).
- `/api/bot/money/...`: bot do Telegram, `x-api-key` = `BOT_SERVICE_KEY`, usuário em `?loginhubId=` (id do TodoAPP).
- Fora de propósito: `/push/*` e `/telegram/*` do MoneyAPP (o TodoAPP já tem os dois, compartilhados) e `/bot/link-telegram`.

## Dono dos dados
`loginhub_id integer` em toda tabela `money_*` = id do usuário no LoginHUB **app 4** (o mesmo de `user_settings.loginhub_id`).
Sem chave estrangeira para `user_settings` de propósito: `/bot/consume-link-token` apaga linhas de `user_settings` ao revincular o Telegram.
`money_user_settings` guarda as preferências do financeiro (`requireReceipts`, `displayName`, `foto`, `leitoresExternos`);
o `telegram_id` continua só em `user_settings`.
Primeiro acesso: o front chama `POST /api/money/auth/bootstrap` (cria `money_user_settings` e as 29 categorias padrão, idempotente).

## Variáveis de ambiente novas (todas opcionais)
`MONEYAPP_CONSUMERS`, `MONEYAPP_CONSELHO_KEY`, `MONEYAPP_OMEGASHELL_KEY` (consumidores de serviço, 32+ caracteres),
`ENFORCE_CONSUMER_CONSENT`, `OLLAMA_MODEL`, `OLLAMA_TEXT_MODEL`. O resto usa o `Config` do TodoAPP
(`JWT_SECRET`, `LOGINHUB_APP_ID`=4, `BOT_SERVICE_KEY`, `OLLAMA_URL`, `TELEGRAM_*`). O `x-user-id` dos consumidores passa a ser o id do TodoAPP.

## Migrar os dados
`scripts/money-migrar-dados.sh` (ensaio, não grava) e `scripts/money-migrar-dados.sh --aplicar`. Usuário casado por e-mail no
LoginHUB (app 3 -> app 4); quem não casa é listado e não migrado (`USER_MAP_EXTRA="12:95"` força um par). Preserva os uuid,
reaproveita categorias/empresas de mesmo nome já existentes no destino, é idempotente e imprime conferência de contagens e saldos.
Não migra `push_subscriptions` (assinatura do navegador é da origem antiga) nem `telegram_link_tokens`.
