/**
 * Cadastro de quem escolheu um plano na página de venda (/assine).
 * Rota pública do backend (`/api/money/public/clientes`): quem compra ainda não tem conta.
 */
import type { Ciclo, ModuloId } from './planos';

const BACKEND_API = (import.meta.env.VITE_API_BASE_URL as string) || '/api';

export class ErroDeVenda extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}

export interface DadosCliente {
  nome: string;
  email: string;
  telefone?: string;
  documento: string;
  modulos: ModuloId[];
  ciclo: Ciclo;
  afiliado?: string | null;
}

export async function salvarCliente(dados: DadosCliente): Promise<void> {
  let resposta: Response;
  try {
    resposta = await fetch(`${BACKEND_API}/money/public/clientes`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(dados),
    });
  } catch {
    throw new ErroDeVenda('Sem conexão. Confira a internet e tente de novo.', 0);
  }
  if (!resposta.ok) {
    const corpo = (await resposta.json().catch(() => ({}))) as { message?: string };
    throw new ErroDeVenda(corpo.message || 'Confira os dados e tente de novo.', resposta.status);
  }
}

const repetido = (d: string) => /^(\d)\1+$/.test(d);

function cpfValido(d: string): boolean {
  if (d.length !== 11 || repetido(d)) return false;
  const digito = (ate: number) => {
    let soma = 0;
    for (let i = 0; i < ate; i++) soma += Number(d[i]) * (ate + 1 - i);
    const resto = (soma * 10) % 11;
    return resto === 10 ? 0 : resto;
  };
  return digito(9) === Number(d[9]) && digito(10) === Number(d[10]);
}

function cnpjValido(d: string): boolean {
  if (d.length !== 14 || repetido(d)) return false;
  const digito = (ate: number) => {
    const pesos = ate === 12 ? [5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2] : [6, 5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2];
    let soma = 0;
    for (let i = 0; i < ate; i++) soma += Number(d[i]) * (pesos[i] ?? 0);
    const resto = soma % 11;
    return resto < 2 ? 0 : 11 - resto;
  };
  return digito(12) === Number(d[12]) && digito(13) === Number(d[13]);
}

/** Confere os dígitos verificadores antes de enviar (o backend confere de novo). */
export function documentoValido(texto: string): boolean {
  const d = texto.replace(/\D/g, '');
  return d.length === 11 ? cpfValido(d) : d.length === 14 ? cnpjValido(d) : false;
}
