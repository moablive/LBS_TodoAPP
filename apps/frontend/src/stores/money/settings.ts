import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { api } from '@/lib/money/api';
import { useAuthStore } from '@/stores/auth';
import type { UserSettings } from '@/lib/money/models';

interface BootstrapResponse {
  id: number;
  name: string;
  email: string;
  settings: UserSettings;
}

const PADRAO: UserSettings = { requireReceipts: true, displayName: null, foto: null };

/** E-mail do JWT do LoginHUB (só leitura do claim; quem valida é o servidor). */
function emailDoToken(token: string | null): string {
  if (!token) return '';
  try {
    const corpo = token.split('.')[1] ?? '';
    const json = JSON.parse(atob(corpo.replace(/-/g, '+').replace(/_/g, '/'))) as { email?: unknown };
    return typeof json.email === 'string' ? json.email : '';
  } catch {
    return '';
  }
}

/**
 * Preferências do financeiro (ex-`user.settings` do MoneyApp). A sessão em si é a do
 * TodoApp (`useAuthStore`); aqui só vive o que é do lado financeiro.
 * `bootstrap` (POST /api/money/auth/bootstrap, idempotente) cria settings e categorias
 * padrão no primeiro acesso e precisa rodar antes de qualquer outra chamada.
 */
export const useMoneySettingsStore = defineStore('moneySettings', () => {
  const settings = ref<UserSettings>({ ...PADRAO });
  const pronto = ref(false);
  let emVoo: Promise<void> | null = null;

  const email = computed(() => emailDoToken(useAuthStore().token));

  function bootstrap(): Promise<void> {
    if (pronto.value) return Promise.resolve();
    if (!emVoo) {
      emVoo = api
        .post<BootstrapResponse>('/auth/bootstrap', {})
        .then((r) => {
          settings.value = { ...PADRAO, ...r.settings };
          pronto.value = true;
        })
        .finally(() => { emVoo = null; });
    }
    return emVoo;
  }

  async function updateSettings(patch: Partial<Pick<UserSettings, 'requireReceipts' | 'displayName' | 'foto'>>): Promise<void> {
    settings.value = { ...PADRAO, ...(await api.patch<UserSettings>('/users/me/settings', patch)) };
  }

  /** Relê do servidor (foto/nome trocados em outro aparelho). Falha calada: fica o que havia. */
  async function recarregaSettings(): Promise<void> {
    try {
      settings.value = { ...PADRAO, ...(await api.get<UserSettings>('/users/me/settings')) };
    } catch { /* mantém */ }
  }

  return { settings, pronto, email, bootstrap, updateSettings, recarregaSettings };
});
