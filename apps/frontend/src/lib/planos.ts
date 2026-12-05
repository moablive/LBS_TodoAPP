/**
 * Módulos e preços do Não Te Esquece (página de venda). Fonte única: a página e o cadastro leem daqui.
 * Valores em reais; o ciclo anual cobra 10 meses (2 meses de desconto).
 */
export type ModuloId = 'tarefas' | 'notas' | 'email' | 'dinheiro';
export type Ciclo = 'mensal' | 'anual';

export interface Modulo {
  id: ModuloId;
  nome: string;
  resumo: string;
  mensal: number;
  itens: string[];
}

export const MODULOS: Modulo[] = [
  {
    id: 'tarefas',
    nome: 'Tarefas e Agenda',
    resumo: 'Kanban, calendário e lembretes',
    mensal: 9.9,
    itens: ['Quadro kanban e lista por grupos', 'Calendário com assinaturas externas', 'Lembretes no Telegram e no celular'],
  },
  {
    id: 'notas',
    nome: 'Notas',
    resumo: 'Pastas, espaços e busca',
    mensal: 9.9,
    itens: ['Pastas e espaços de trabalho', 'Lembrete por nota', 'Criar e buscar notas pelo bot'],
  },
  {
    id: 'email',
    nome: 'E-mail',
    resumo: 'Caixa unificada e resumo diário',
    mensal: 14.9,
    itens: ['Várias contas numa tela só', 'Resumo diário no Telegram', 'Transforme um e-mail em tarefa'],
  },
  {
    id: 'dinheiro',
    nome: 'Dinheiro',
    resumo: 'Contas, cartões, IA e voz',
    mensal: 19.9,
    itens: ['Lançamentos, categorias e empréstimos', 'Foto do comprovante vira lançamento', 'Aviso de vencimento no Telegram'],
  },
];

export const COMPLETO_MENSAL = 34.9;
export const MESES_COBRADOS_NO_ANO = 10;

export const precoModulo = (m: Modulo, ciclo: Ciclo): number => (ciclo === 'mensal' ? m.mensal : m.mensal * MESES_COBRADOS_NO_ANO);
export const precoCompleto = (ciclo: Ciclo): number => (ciclo === 'mensal' ? COMPLETO_MENSAL : COMPLETO_MENSAL * MESES_COBRADOS_NO_ANO);

export interface Cotacao {
  /** Soma dos módulos marcados, sem desconto. */
  soma: number;
  /** O que a pessoa paga: o menor entre a soma e o plano Completo. */
  total: number;
  /** Está valendo o preço do Completo (todos os módulos ou soma acima dele). */
  completo: boolean;
  /** Quanto falta para levar todos os módulos (0 quando já vale o Completo). */
  falta: number;
  /** Economia em relação a comprar os módulos soltos. */
  economia: number;
}

export function cotar(ids: ModuloId[], ciclo: Ciclo): Cotacao {
  const marcados = MODULOS.filter((m) => ids.includes(m.id));
  const soma = marcados.reduce((s, m) => s + precoModulo(m, ciclo), 0);
  const cheio = precoCompleto(ciclo);
  const todos = marcados.length === MODULOS.length;
  const completo = marcados.length > 0 && (todos || soma >= cheio);
  const total = completo ? cheio : soma;
  const somaTodos = MODULOS.reduce((s, m) => s + precoModulo(m, ciclo), 0);
  return {
    soma,
    total,
    completo,
    falta: marcados.length === 0 || completo ? 0 : cheio - soma,
    economia: completo ? somaTodos - cheio : 0,
  };
}

export const brl = (n: number): string => n.toLocaleString('pt-BR', { style: 'currency', currency: 'BRL' });
