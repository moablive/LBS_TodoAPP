-- Plano escolhido na página de venda (/assine): módulos e ciclo. Nulo em quem se cadastrou antes.
alter table money_clientes add column if not exists modulos text[];
alter table money_clientes add column if not exists ciclo varchar(10);
