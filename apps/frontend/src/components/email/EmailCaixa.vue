<template>
  <div class="flex-1 min-h-0 flex gap-4">
    <!-- Lista (some no celular quando uma mensagem está aberta) -->
    <section
      class="flex flex-col min-h-0 w-full md:w-[380px] md:shrink-0"
      :class="mail.activeMessage ? 'max-md:hidden' : ''"
    >
      <div class="flex flex-wrap items-center gap-2 mb-3">
        <div class="flex-1 min-w-[140px] bg-[var(--bg-hover)] rounded-md px-3 py-1.5 flex items-center gap-2 border border-white/5">
          <MagnifyingGlassIcon class="w-4 h-4 text-[var(--muted)]" />
          <input
            v-model="mail.filters.q"
            type="text"
            placeholder="Buscar e-mails"
            class="bg-transparent border-none outline-none text-[13px] text-[var(--text)] placeholder-[var(--muted)] w-full"
            @input="onSearch"
          />
        </div>
        <select
          v-if="mail.accounts.length > 1"
          v-model="mail.filters.accountId"
          class="bg-[var(--bg-hover)] rounded-md px-2 py-1.5 text-[13px] text-[var(--text)] outline-none border border-white/5"
          aria-label="Conta"
          @change="reload"
        >
          <option :value="null">Todas as contas</option>
          <option v-for="a in mail.accounts" :key="a.id" :value="a.id">{{ a.label }}</option>
        </select>
      </div>

      <div class="flex flex-wrap items-center gap-1.5 mb-3">
        <button
          v-for="c in chips"
          :key="String(c.value)"
          class="px-2.5 py-1 rounded-full text-[12px] font-medium transition-colors"
          :class="mail.filters.category === c.value ? 'bg-[var(--accent)] text-white' : 'bg-[var(--bg-hover)] text-[var(--muted)] hover:text-[var(--text)]'"
          @click="setCategory(c.value)"
        >
          {{ c.label }}
        </button>
        <button
          class="px-2.5 py-1 rounded-full text-[12px] font-medium transition-colors"
          :class="mail.filters.unreadOnly ? 'bg-[var(--accent)] text-white' : 'bg-[var(--bg-hover)] text-[var(--muted)] hover:text-[var(--text)]'"
          @click="toggleUnread"
        >
          Não lidos
        </button>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto custom-scrollbar rounded-xl bg-[var(--bg-card)] border border-[var(--border-soft)]">
        <p v-if="mail.loadingMessages && !mail.messages.length" class="text-[13px] text-[var(--muted)] p-4">Carregando…</p>
        <div v-else-if="!mail.messages.length" class="text-center text-[var(--muted)] text-[14px] py-14 px-4">
          <InboxIcon class="w-10 h-10 mx-auto mb-3 opacity-50" />
          <template v-if="!mail.accounts.length">
            Nenhuma caixa conectada ainda.
            <p class="mt-2">
              <button class="text-[var(--accent)] hover:underline" @click="emit('open-config')">Conectar uma caixa de e-mail</button>
            </p>
          </template>
          <template v-else-if="hasFilters">Nenhum e-mail com esses filtros.</template>
          <template v-else>Nada por aqui ainda. A primeira sincronização pode levar alguns minutos.</template>
        </div>

        <ul v-else>
          <li v-for="m in mail.messages" :key="m.id">
            <button
              class="w-full text-left px-4 py-3 border-b border-[var(--border-soft)] hover:bg-[var(--bg-hover)] transition-colors"
              :class="mail.activeMessage?.id === m.id ? 'bg-[var(--bg-hover)]' : ''"
              @click="open(m.id)"
            >
              <div class="flex items-center gap-2">
                <span v-if="!m.isRead" class="w-2 h-2 rounded-full bg-[var(--accent)] shrink-0" title="Não lido"></span>
                <span class="text-[14px] truncate" :class="m.isRead ? 'text-[var(--muted)]' : 'text-[var(--text)] font-semibold'">
                  {{ senderName(m) }}
                </span>
                <span class="ml-auto text-[11px] text-[var(--muted)] shrink-0">{{ shortDate(m.receivedAt) }}</span>
              </div>
              <p class="text-[13px] truncate" :class="m.isRead ? 'text-[var(--muted)]' : 'text-[var(--text)]'">
                {{ m.subject || '(sem assunto)' }}
              </p>
              <p class="text-[12px] text-[var(--muted)] truncate">{{ m.snippet }}</p>
              <div class="flex items-center gap-1.5 mt-1.5">
                <span class="px-1.5 py-0.5 rounded text-[10px] font-medium" :class="CATEGORY_CLASS[m.category]">
                  {{ CATEGORY_LABEL[m.category] }}
                </span>
                <span v-if="m.suggestionId" class="px-1.5 py-0.5 rounded text-[10px] font-medium bg-[#30d158]/20 text-[#30d158]">
                  Proposta de tarefa
                </span>
                <span v-if="mail.accounts.length > 1" class="text-[10px] text-[var(--muted)] truncate">{{ m.accountLabel }}</span>
              </div>
            </button>
          </li>
          <li v-if="mail.hasMore" class="p-3 text-center">
            <button
              class="text-[13px] text-[var(--accent)] hover:underline disabled:opacity-50"
              :disabled="mail.loadingMore"
              @click="mail.fetchMore()"
            >
              {{ mail.loadingMore ? 'Carregando…' : 'Carregar mais' }}
            </button>
          </li>
        </ul>
      </div>
    </section>

    <!-- Leitura -->
    <section
      class="flex-1 min-w-0 min-h-0 flex flex-col rounded-xl bg-[var(--bg-card)] border border-[var(--border-soft)]"
      :class="mail.activeMessage ? '' : 'max-md:hidden'"
    >
      <div v-if="openError" class="p-4 text-[13px] text-[#ff3b30]">{{ openError }}</div>
      <div v-else-if="!mail.activeMessage" class="flex-1 flex items-center justify-center text-[var(--muted)] text-[14px]">
        Escolha um e-mail para ler.
      </div>
      <template v-else>
        <header class="p-4 border-b border-[var(--border-soft)]">
          <button class="md:hidden text-[13px] text-[var(--accent)] mb-2" @click="mail.activeMessage = null">← Voltar</button>
          <h2 class="text-[18px] font-semibold text-[var(--text)] break-words">
            {{ mail.activeMessage.subject || '(sem assunto)' }}
          </h2>
          <p class="text-[13px] text-[var(--muted)] mt-1 break-words">
            {{ senderName(mail.activeMessage) }}
            <span v-if="mail.activeMessage.fromName">&lt;{{ mail.activeMessage.fromEmail }}&gt;</span>
          </p>
          <p v-if="mail.activeMessage.toText" class="text-[12px] text-[var(--muted)] break-words">Para: {{ mail.activeMessage.toText }}</p>
          <p class="text-[12px] text-[var(--muted)]">{{ longDate(mail.activeMessage.receivedAt) }} · {{ mail.activeMessage.accountLabel }}</p>
          <div class="flex flex-wrap items-center gap-2 mt-3">
            <label class="text-[12px] text-[var(--muted)] flex items-center gap-2">
              Categoria
              <select
                :value="mail.activeMessage.category"
                class="bg-[var(--bg-hover)] rounded-lg px-2 py-1 text-[13px] text-[var(--text)] outline-none border border-transparent focus:border-[var(--accent)]"
                @change="reclassify(($event.target as HTMLSelectElement).value as MailCategory)"
              >
                <option v-for="(label, key) in CATEGORY_LABEL" :key="key" :value="key">{{ label }}</option>
              </select>
            </label>
            <button
              v-if="mail.activeMessage.suggestionId"
              class="text-[12px] text-[#30d158] hover:underline"
              @click="emit('open-suggestions')"
            >
              Ver proposta de tarefa
            </button>
          </div>
        </header>
        <!-- Texto puro: {{ }} escapa tudo e whitespace-pre-wrap preserva as quebras (nunca innerHTML). -->
        <div class="flex-1 min-h-0 overflow-y-auto custom-scrollbar p-4">
          <pre class="whitespace-pre-wrap break-words font-sans text-[14px] text-[var(--text)] leading-relaxed">{{ mail.activeMessage.bodyText || '(mensagem sem texto)' }}</pre>
        </div>
      </template>
    </section>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue';
import { InboxIcon, MagnifyingGlassIcon } from '@heroicons/vue/24/outline';
import { mailErrorText, useMailStore } from '@/stores/mail';
import type { MailCategory } from '@/types/mail';
import { CATEGORY_CLASS, CATEGORY_LABEL, longDate, senderName, shortDate } from '@/components/email/mailFormat';

const emit = defineEmits<{ (e: 'open-config'): void; (e: 'open-suggestions'): void }>();

const mail = useMailStore();
const openError = ref('');

const chips: { value: MailCategory | null; label: string }[] = [
  { value: null, label: 'Todos' },
  { value: 'action_needed', label: 'Ação' },
  { value: 'fyi', label: 'Informativo' },
  { value: 'newsletter', label: 'Newsletter' },
  { value: 'noise', label: 'Ruído' },
];

const hasFilters = computed(
  () => !!(mail.filters.q.trim() || mail.filters.category || mail.filters.accountId || mail.filters.unreadOnly),
);

let debounce: number | undefined;
onBeforeUnmount(() => window.clearTimeout(debounce));

async function reload() {
  try {
    await mail.fetchMessages();
  } catch (e) {
    openError.value = mailErrorText(e, 'Não consegui carregar os e-mails.');
  }
}
function onSearch() {
  window.clearTimeout(debounce);
  debounce = window.setTimeout(reload, 300);
}
function setCategory(c: MailCategory | null) {
  mail.filters.category = c;
  reload();
}
function toggleUnread() {
  mail.filters.unreadOnly = !mail.filters.unreadOnly;
  reload();
}

async function open(id: string) {
  openError.value = '';
  try {
    await mail.openMessage(id);
  } catch (e) {
    openError.value = mailErrorText(e, 'Não consegui abrir esse e-mail.');
  }
}

async function reclassify(category: MailCategory) {
  const id = mail.activeMessage?.id;
  if (!id) return;
  try {
    await mail.reclassify(id, category);
  } catch (e) {
    openError.value = mailErrorText(e, 'Não consegui mudar a categoria.');
  }
}
</script>
