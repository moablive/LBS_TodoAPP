import type { MailCategory, MailFolderDto, MailFolderRole, MailPriority } from '@/types/mail';

export const CATEGORY_LABEL: Record<MailCategory, string> = {
  pending: 'Triando…',
  action_needed: 'Ação',
  fyi: 'Informativo',
  newsletter: 'Newsletter',
  noise: 'Ruído',
  none: 'Sem triagem',
};

export const CATEGORY_CLASS: Record<MailCategory, string> = {
  pending: 'bg-white/10 text-[var(--muted)]',
  action_needed: 'bg-[#ff9f0a]/20 text-[#ff9f0a]',
  fyi: 'bg-[#0a84ff]/20 text-[#0a84ff]',
  newsletter: 'bg-[#bf5af2]/20 text-[#bf5af2]',
  noise: 'bg-white/10 text-[var(--muted)]',
  none: 'bg-white/10 text-[var(--muted)]',
};

export const PRIORITY_LABEL: Record<MailPriority, string> = { low: 'Baixa', medium: 'Média', high: 'Alta' };

export function senderName(m: { fromName: string | null; fromEmail: string }): string {
  return m.fromName?.trim() || m.fromEmail || 'Remetente desconhecido';
}

/** Hoje mostra só a hora; no mesmo ano, dia/mês; antes disso, a data completa. */
export function shortDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const now = new Date();
  if (d.toDateString() === now.toDateString()) {
    return d.toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' });
  }
  if (d.getFullYear() === now.getFullYear()) {
    return d.toLocaleDateString('pt-BR', { day: '2-digit', month: 'short' });
  }
  return d.toLocaleDateString('pt-BR');
}

export function longDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime())
    ? ''
    : d.toLocaleString('pt-BR', { dateStyle: 'long', timeStyle: 'short' });
}

/** ISO UTC -> valor de <input type="datetime-local"> (hora local). */
export function isoToLocalInput(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Valor de <input type="datetime-local"> (hora local) -> ISO UTC, ou null se vazio. */
export function localInputToIso(value: string): string | null {
  if (!value) return null;
  const d = new Date(value);
  return Number.isNaN(d.getTime()) ? null : d.toISOString();
}

const ROLE_LABEL: Record<MailFolderRole, string> = {
  inbox: 'Caixa de entrada',
  sent: 'Enviados',
  drafts: 'Rascunhos',
  junk: 'Spam',
  trash: 'Lixeira',
  archive: 'Arquivo',
  all: 'Todos os e-mails',
  flagged: 'Com estrela',
  important: 'Importante',
  other: '',
};

/** Partes do caminho da pasta: "INBOX.Clientes.Ativos" (pontos, Hostinger) ou "Finanças/Bancos" (barras, Gmail). */
export function folderParts(label: string): string[] {
  const parts = label.startsWith('INBOX.') ? label.slice(6).split('.') : label.split('/');
  return parts.filter(Boolean);
}

/** Nome da pasta para a tela: o papel quando há um; senão só o último trecho do caminho ("Finanças/Bancos" → "Bancos"). */
export function folderLabel(f: Pick<MailFolderDto, 'folder' | 'role' | 'label'>): string {
  return ROLE_LABEL[f.role] || folderParts(f.label || f.folder).pop() || f.folder;
}

/** Nível de aninhamento (0 = raiz) para recuar a pasta na lista. */
export function folderDepth(f: Pick<MailFolderDto, 'folder' | 'role' | 'label'>): number {
  if (f.role !== 'other') return 0;
  return Math.max(0, folderParts(f.label || f.folder).length - 1);
}

/** Caminho de uma pasta própria como lista de nomes ([] para Entrada, Enviados e as demais com papel). */
export function folderPath(f: Pick<MailFolderDto, 'folder' | 'role' | 'label'>): string[] {
  return f.role === 'other' ? folderParts(f.label || f.folder) : [];
}
