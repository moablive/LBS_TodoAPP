-- Todas as pastas passam a sincronizar (pedido do dono, 03/12/2026). Ficam fora só as visões que repetem a caixa inteira no Gmail.
UPDATE mail_folders SET enabled = true
 WHERE role NOT IN ('all', 'flagged')
   AND folder NOT IN ('[Gmail]/Important', '[Gmail]/Importante');
