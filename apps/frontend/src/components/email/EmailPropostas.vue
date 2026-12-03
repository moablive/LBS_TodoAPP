<template>
  <div class="flex-1 min-h-0 overflow-y-auto custom-scrollbar">
    <p v-if="mail.loadingSuggestions && !mail.suggestions.length" class="text-[13px] text-[var(--muted)] p-4">Carregando…</p>
    <div v-else-if="!mail.suggestions.length" class="text-center text-[var(--muted)] text-[14px] py-16 px-4">
      <SparklesIcon class="w-10 h-10 mx-auto mb-3 opacity-50" />
      Nenhuma proposta de tarefa no momento.
      <p class="text-[12px] mt-1">Quando um e-mail pedir uma ação sua, ele aparece aqui para você aprovar.</p>
    </div>

    <ul v-else class="space-y-3 pb-6">
      <li
        v-for="s in mail.suggestions"
        :key="s.id"
        class="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-soft)] p-4"
      >
        <p class="text-[12px] text-[var(--muted)] mb-2 truncate">
          <EnvelopeIcon class="w-3.5 h-3.5 inline -mt-0.5 mr-1" />
          {{ senderName(s.message) }} · {{ s.message.subject || '(sem assunto)' }} · {{ shortDate(s.message.receivedAt) }}
        </p>

        <input
          v-model="draft(s).title"
          type="text"
          maxlength="200"
          class="w-full bg-[var(--bg-hover)] rounded-lg px-3 py-2 text-[15px] font-medium text-[var(--text)] outline-none border border-transparent focus:border-[var(--accent)]"
          aria-label="Título da tarefa"
        />
        <p v-if="s.summary" class="text-[13px] text-[var(--muted)] mt-2 whitespace-pre-line">{{ s.summary }}</p>

        <div class="flex flex-wrap items-center gap-3 mt-3">
          <label class="flex items-center gap-2 text-[12px] text-[var(--muted)]">
            Prazo
            <input
              v-model="draft(s).due"
              type="datetime-local"
              class="bg-[var(--bg-hover)] rounded-lg px-2 py-1 text-[13px] text-[var(--text)] outline-none border border-transparent focus:border-[var(--accent)]"
            />
          </label>
          <label class="flex items-center gap-2 text-[12px] text-[var(--muted)]">
            Prioridade
            <select
              v-model="draft(s).priority"
              class="bg-[var(--bg-hover)] rounded-lg px-2 py-1 text-[13px] text-[var(--text)] outline-none border border-transparent focus:border-[var(--accent)]"
            >
              <option v-for="(label, key) in PRIORITY_LABEL" :key="key" :value="key">{{ label }}</option>
            </select>
          </label>
          <span class="text-[11px] text-[var(--muted)] ml-auto" :title="'Confiança do modelo'">
            confiança {{ Math.round(s.confidence * 100) }}%
          </span>
        </div>

        <p v-if="errors[s.id]" class="text-[12px] text-[#ff3b30] mt-2">{{ errors[s.id] }}</p>

        <div class="flex justify-end gap-2 mt-4">
          <button
            class="px-4 py-2 text-[13px] font-medium text-[var(--text)] bg-[var(--bg-hover)] hover:bg-white hover:text-black rounded-xl transition-colors disabled:opacity-50"
            :disabled="busy[s.id]"
            @click="dismiss(s)"
          >
            Ignorar
          </button>
          <button
            class="px-4 py-2 text-[13px] font-medium text-white bg-[var(--accent)] hover:opacity-90 rounded-xl transition-colors disabled:opacity-50"
            :disabled="busy[s.id] || !draft(s).title.trim()"
            @click="approve(s)"
          >
            {{ busy[s.id] ? 'Criando…' : 'Criar tarefa' }}
          </button>
        </div>
      </li>
    </ul>
  </div>
</template>

<script setup lang="ts">
import { reactive } from 'vue';
import { EnvelopeIcon, SparklesIcon } from '@heroicons/vue/24/outline';
import { mailErrorText, useMailStore } from '@/stores/mail';
import type { MailPriority, MailSuggestionDto } from '@/types/mail';
import {
  PRIORITY_LABEL,
  isoToLocalInput,
  localInputToIso,
  senderName,
  shortDate,
} from '@/components/email/mailFormat';

interface Draft {
  title: string;
  due: string;
  priority: MailPriority;
}

const mail = useMailStore();
const drafts = reactive<Record<string, Draft>>({});
const busy = reactive<Record<string, boolean>>({});
const errors = reactive<Record<string, string>>({});

/** Rascunho editável da proposta; nasce dos valores sugeridos pelo servidor. */
function draft(s: MailSuggestionDto): Draft {
  const existing = drafts[s.id];
  if (existing) return existing;
  const novo: Draft = { title: s.title, due: isoToLocalInput(s.dueAt), priority: s.priority };
  drafts[s.id] = novo;
  return drafts[s.id] ?? novo;
}

async function approve(s: MailSuggestionDto) {
  const d = draft(s);
  busy[s.id] = true;
  errors[s.id] = '';
  try {
    await mail.approve(s.id, { title: d.title.trim(), dueAt: localInputToIso(d.due), priority: d.priority });
  } catch (e) {
    errors[s.id] = mailErrorText(e, 'Não consegui criar a tarefa. Tente de novo.');
  } finally {
    busy[s.id] = false;
  }
}

async function dismiss(s: MailSuggestionDto) {
  busy[s.id] = true;
  errors[s.id] = '';
  try {
    await mail.dismiss(s.id);
  } catch (e) {
    errors[s.id] = mailErrorText(e, 'Não consegui ignorar. Tente de novo.');
  } finally {
    busy[s.id] = false;
  }
}
</script>
