// Tipos do módulo de e-mail (contrato: /api/mail/*). Datas em ISO UTC.

export type MailProvider = 'gmail' | 'imap';
export type MailAccountStatus = 'pending' | 'ok' | 'error';
export type MailCategory = 'pending' | 'action_needed' | 'fyi' | 'newsletter' | 'noise';
export type MailPriority = 'low' | 'medium' | 'high';
export type MailSuggestionStatus = 'pending' | 'approved' | 'dismissed';

export interface MailAccountDto {
  id: string;
  label: string;
  email: string;
  provider: MailProvider;
  imapHost: string;
  imapPort: number;
  imapUser: string;
  syncDays: number;
  enabled: boolean;
  status: MailAccountStatus;
  lastError: string | null;
  lastSyncAt: string | null;
  createdAt: string;
}

export interface MailMessageSummaryDto {
  id: string;
  accountId: string;
  accountLabel: string;
  fromName: string | null;
  fromEmail: string;
  subject: string;
  snippet: string;
  receivedAt: string;
  isRead: boolean;
  category: MailCategory;
  suggestionId: string | null;
}

export interface MailMessageDto extends MailMessageSummaryDto {
  toText: string | null;
  bodyText: string;
}

export interface MailSuggestionDto {
  id: string;
  messageId: string;
  title: string;
  dueAt: string | null;
  priority: MailPriority;
  summary: string;
  confidence: number;
  status: MailSuggestionStatus;
  taskId: string | null;
  createdAt: string;
  decidedAt: string | null;
  message: {
    fromName: string | null;
    fromEmail: string;
    subject: string;
    receivedAt: string;
    accountLabel: string;
  };
}

export interface MailRuleDto {
  id: string;
  kind: 'vip' | 'ignore';
  matchType: 'email' | 'domain';
  pattern: string;
  createdAt: string;
}

export interface MailSettingsDto {
  llmEnabled: boolean;
  digestEnabled: boolean;
  digestTime: string;
}

export interface CreateMailAccountDto {
  label: string;
  email: string;
  provider: MailProvider;
  password: string;
  imapHost?: string;
  imapPort?: number;
  imapUser?: string;
  syncDays?: number;
}

export interface UpdateMailAccountDto {
  label?: string;
  enabled?: boolean;
  password?: string;
  syncDays?: number;
}

export interface ApproveSuggestionDto {
  title?: string;
  dueAt?: string | null;
  priority?: MailPriority;
  groupId?: string;
}

export interface MailMessageFilters {
  accountId: string | null;
  category: MailCategory | null;
  unreadOnly: boolean;
  q: string;
}
