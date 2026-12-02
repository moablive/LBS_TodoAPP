<template>
  <div class="fixed inset-0 z-[130] flex items-center justify-center bg-black/60 backdrop-blur-sm" @click.self="emit('close')">
    <div class="bg-[var(--bg-card)] border border-black/20 rounded-2xl shadow-2xl p-6 w-full max-w-md mx-4 max-h-[90vh] overflow-y-auto custom-scrollbar">
      <div class="flex items-center justify-between mb-5">
        <h2 class="text-xl font-semibold text-[var(--text)] flex items-center gap-2">
          <BellAlertIcon class="w-5 h-5 text-[var(--muted)]" /> Avisos das notas
        </h2>
        <button class="text-[var(--muted)] hover:text-[var(--text)] p-1" title="Fechar" @click="emit('close')">
          <XMarkIcon class="w-5 h-5" />
        </button>
      </div>

      <p v-if="loadError" class="text-[13px] text-[#ff3b30] mb-4">{{ loadError }}</p>

      <div v-if="settings" class="rounded-xl bg-[var(--bg)] divide-y divide-[var(--border-soft)]">
        <label class="flex items-center justify-between gap-4 px-4 py-3">
          <span class="text-[14px] text-[var(--text)]">Avisar por push</span>
          <ToggleSwitch v-model="settings.notifyPush" />
        </label>
        <label class="flex items-center justify-between gap-4 px-4 py-3">
          <span class="text-[14px] text-[var(--text)]">Avisar pelo Telegram</span>
          <ToggleSwitch v-model="settings.notifyTelegram" />
        </label>
        <label class="flex items-center justify-between gap-4 px-4 py-3">
          <span class="text-[14px] text-[var(--text)]">Resumo diário: notas para rever hoje</span>
          <ToggleSwitch v-model="settings.dailyDigestEnabled" />
        </label>
        <div v-if="settings.dailyDigestEnabled" class="flex items-center justify-between gap-4 px-4 py-3">
          <span class="text-[14px] text-[var(--text)]">Horário do resumo</span>
          <input
            v-model="settings.dailyDigestTime"
            type="time"
            class="bg-[var(--bg-hover)] rounded-lg px-3 py-1.5 text-[14px] text-[var(--text)] outline-none border border-transparent focus:border-[var(--accent)]"
          />
        </div>
        <div v-if="settings.notifyTelegram" class="flex items-center justify-between gap-4 px-4 py-3">
          <span class="text-[14px] text-[var(--text)]">Como o bot te chama</span>
          <input
            v-model="displayNameInput"
            type="text"
            maxlength="60"
            placeholder="Patrão"
            class="w-40 bg-[var(--bg-hover)] rounded-lg px-3 py-1.5 text-[14px] text-[var(--text)] placeholder-[var(--muted)] outline-none border border-transparent focus:border-[var(--accent)]"
          />
        </div>
      </div>
      <p v-else-if="!loadError" class="text-[13px] text-[var(--muted)]">Carregando…</p>

      <p class="text-[12px] text-[var(--muted)] mt-3">
        Ativar o push neste aparelho e vincular o Telegram ficam nas Configurações do app.
      </p>

      <div class="flex justify-end gap-3 mt-6">
        <button
          class="px-4 py-2 text-[13px] font-medium text-[var(--text)] bg-[var(--bg-hover)] hover:bg-white hover:text-black rounded-xl transition-colors"
          @click="emit('close')"
        >
          Fechar
        </button>
        <button
          :disabled="!settings || saving"
          class="px-4 py-2 text-[13px] font-medium text-white bg-[var(--accent)] hover:opacity-90 disabled:opacity-50 rounded-xl transition-colors"
          @click="save"
        >
          {{ saving ? 'Salvando…' : 'Salvar' }}
        </button>
      </div>
      <p v-if="saveError" class="text-[12px] text-[#ff3b30] mt-2 text-right">{{ saveError }}</p>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { BellAlertIcon, XMarkIcon } from '@heroicons/vue/24/outline';
import { api } from '@/api/client';
import ToggleSwitch from '@/components/ToggleSwitch.vue';
import type { NoteReminderSettingsDto } from '@/types/notes';

const emit = defineEmits<{ (e: 'close'): void }>();

const settings = ref<NoteReminderSettingsDto | null>(null);
const displayNameInput = ref('');
const loadError = ref('');
const saveError = ref('');
const saving = ref(false);

onMounted(async () => {
  try {
    const s = await api.get<NoteReminderSettingsDto>('/note-reminders');
    settings.value = s;
    displayNameInput.value = s.displayName ?? '';
  } catch {
    loadError.value = 'Não consegui carregar as configurações de avisos.';
  }
});

async function save() {
  if (!settings.value) return;
  saving.value = true;
  saveError.value = '';
  try {
    const body: NoteReminderSettingsDto = {
      ...settings.value,
      displayName: displayNameInput.value.trim() || null,
    };
    settings.value = await api.patch<NoteReminderSettingsDto>('/note-reminders', body);
    emit('close');
  } catch {
    saveError.value = 'Não consegui salvar. Tente de novo.';
  } finally {
    saving.value = false;
  }
}
</script>
