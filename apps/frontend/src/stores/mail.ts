import { defineStore } from 'pinia';
import { api, ApiError } from '@/api/client';
import { useTasksStore } from '@/stores/tasks';
import type {
  ApproveSuggestionDto,
  CreateMailAccountDto,
  MailAccountDto,
  MailCategory,
  MailMessageDto,
  MailMessageFilters,
  MailMessageSummaryDto,
  MailRuleDto,
  MailSettingsDto,
  MailSuggestionDto,
  UpdateMailAccountDto,
} from '@/types/mail';

const PAGE = 50;

/** Mensagem legível de um erro da API (corpo { error, message }) ou genérico. */
export function mailErrorText(e: unknown, fallback: string): string {
  if (e instanceof ApiError && e.body && typeof e.body === 'object') {
    const b = e.body as { error?: unknown; message?: unknown };
    if (b.error === 'mail_disabled') return 'O e-mail não está habilitado no servidor (falta a chave de cifra).';
    if (typeof b.message === 'string' && b.message) return b.message;
  }
  return fallback;
}

export const useMailStore = defineStore('mail', {
  state: () => ({
    accounts: [] as MailAccountDto[],
    messages: [] as MailMessageSummaryDto[],
    suggestions: [] as MailSuggestionDto[],
    rules: [] as MailRuleDto[],
    settings: null as MailSettingsDto | null,
    activeMessage: null as MailMessageDto | null,
    filters: { accountId: null, category: null, unreadOnly: false, q: '' } as MailMessageFilters,
    loadingMessages: false,
    loadingMore: false,
    hasMore: false,
    loadingSuggestions: false,
    loadError: '',
    loaded: false,
  }),
  getters: {
    pendingCount: (s) => s.suggestions.filter((x) => x.status === 'pending').length,
  },
  actions: {
    messageQuery(before?: string): string {
      const p = new URLSearchParams();
      const f = this.filters;
      if (f.accountId) p.set('accountId', f.accountId);
      if (f.category) p.set('category', f.category);
      if (f.unreadOnly) p.set('unread', 'true');
      if (f.q.trim()) p.set('q', f.q.trim());
      p.set('limit', String(PAGE));
      if (before) p.set('before', before);
      return p.toString();
    },
    async init() {
      this.loadError = '';
      try {
        const [accounts, suggestions] = await Promise.all([
          api.get<MailAccountDto[]>('/mail/accounts'),
          api.get<MailSuggestionDto[]>('/mail/suggestions?status=pending'),
        ]);
        this.accounts = accounts;
        this.suggestions = suggestions;
        await this.fetchMessages();
        this.loaded = true;
      } catch (e) {
        this.loadError = mailErrorText(e, 'Não consegui carregar o e-mail. Tente de novo.');
      }
    },
    async fetchMessages() {
      this.loadingMessages = true;
      try {
        const rows = await api.get<MailMessageSummaryDto[]>(`/mail/messages?${this.messageQuery()}`);
        this.messages = rows;
        this.hasMore = rows.length >= PAGE;
      } finally {
        this.loadingMessages = false;
      }
    },
    async fetchMore() {
      const last = this.messages[this.messages.length - 1];
      if (!last || this.loadingMore || !this.hasMore) return;
      this.loadingMore = true;
      try {
        const rows = await api.get<MailMessageSummaryDto[]>(`/mail/messages?${this.messageQuery(last.receivedAt)}`);
        this.messages.push(...rows);
        this.hasMore = rows.length >= PAGE;
      } finally {
        this.loadingMore = false;
      }
    },
    async openMessage(id: string) {
      const msg = await api.get<MailMessageDto>(`/mail/messages/${id}`);
      this.activeMessage = msg;
      const row = this.messages.find((m) => m.id === id);
      if (row) row.isRead = true;
    },
    async reclassify(id: string, category: MailCategory) {
      const updated = await api.post<MailMessageSummaryDto>(`/mail/messages/${id}/triage`, { category });
      const idx = this.messages.findIndex((m) => m.id === id);
      if (idx !== -1) this.messages[idx] = updated;
      if (this.activeMessage?.id === id) this.activeMessage = { ...this.activeMessage, ...updated };
    },
    async fetchSuggestions() {
      this.loadingSuggestions = true;
      try {
        this.suggestions = await api.get<MailSuggestionDto[]>('/mail/suggestions?status=pending');
      } finally {
        this.loadingSuggestions = false;
      }
    },
    /** Cria a tarefa da proposta; recarrega as tarefas para ela aparecer nas outras visões. */
    async approve(id: string, body: ApproveSuggestionDto) {
      await api.post(`/mail/suggestions/${id}/approve`, body);
      this.suggestions = this.suggestions.filter((s) => s.id !== id);
      for (const m of this.messages) if (m.suggestionId === id) m.suggestionId = null;
      await useTasksStore().fetchAll();
    },
    async dismiss(id: string) {
      await api.post(`/mail/suggestions/${id}/dismiss`);
      this.suggestions = this.suggestions.filter((s) => s.id !== id);
    },
    // ── Contas ─────────────────────────────────────────────────────────
    async fetchAccounts() {
      this.accounts = await api.get<MailAccountDto[]>('/mail/accounts');
    },
    async addAccount(body: CreateMailAccountDto) {
      const acc = await api.post<MailAccountDto>('/mail/accounts', body);
      this.accounts.push(acc);
      return acc;
    },
    async updateAccount(id: string, body: UpdateMailAccountDto) {
      const acc = await api.patch<MailAccountDto>(`/mail/accounts/${id}`, body);
      const idx = this.accounts.findIndex((a) => a.id === id);
      if (idx !== -1) this.accounts[idx] = acc;
      return acc;
    },
    async removeAccount(id: string) {
      await api.delete(`/mail/accounts/${id}`);
      this.accounts = this.accounts.filter((a) => a.id !== id);
      this.messages = this.messages.filter((m) => m.accountId !== id);
      if (this.filters.accountId === id) this.filters.accountId = null;
      await this.fetchSuggestions();
    },
    async syncAccount(id: string) {
      await api.post(`/mail/accounts/${id}/sync`);
    },
    // ── Regras e ajustes ───────────────────────────────────────────────
    async fetchRules() {
      this.rules = await api.get<MailRuleDto[]>('/mail/rules');
    },
    async addRule(kind: MailRuleDto['kind'], matchType: MailRuleDto['matchType'], pattern: string) {
      const rule = await api.post<MailRuleDto>('/mail/rules', { kind, matchType, pattern });
      this.rules.push(rule);
    },
    async removeRule(id: string) {
      await api.delete(`/mail/rules/${id}`);
      this.rules = this.rules.filter((r) => r.id !== id);
    },
    async fetchSettings() {
      this.settings = await api.get<MailSettingsDto>('/mail/settings');
    },
    async saveSettings(patch: Partial<MailSettingsDto>) {
      this.settings = await api.patch<MailSettingsDto>('/mail/settings', patch);
    },
  },
});
