<script setup lang="ts">
// Caixa de busca única do app: cápsula redonda com o ícone da visão em que a pessoa está, campo e "limpar".
// Todas as buscas (tarefas, calendário, notas, e-mail, dinheiro) usam esta, para ficarem iguais.
import { ref, type Component } from 'vue';
import { XMarkIcon } from '@heroicons/vue/24/outline';

defineOptions({ inheritAttrs: false });
const props = defineProps<{
  modelValue: string;
  icone: Component;
  placeholder: string;
  /** Ocupa a largura toda do contêiner (filtros dentro de tabelas); padrão: largura fixa da barra do topo. */
  cheia?: boolean;
}>();
const emit = defineEmits<{ 'update:modelValue': [valor: string]; limpar: [] }>();

const campo = ref<HTMLInputElement | null>(null);
defineExpose({ focus: () => campo.value?.focus(), campo });

function limpar() {
  emit('update:modelValue', '');
  emit('limpar');
  campo.value?.focus();
}
</script>

<template>
  <label
    class="flex items-center gap-2 h-9 pl-1 pr-2 rounded-full bg-[var(--bg-hover)] border border-white/5 focus-within:border-[var(--accent)] transition-colors min-w-0"
    :class="[props.cheia ? 'w-full' : 'w-36 sm:w-64', modelValue.trim() ? 'border-[var(--accent)]' : '']"
  >
    <span class="grid place-items-center w-7 h-7 rounded-full bg-[var(--accent)] text-white shrink-0" aria-hidden="true">
      <component :is="icone" class="w-4 h-4" />
    </span>
    <input
      ref="campo"
      v-bind="$attrs"
      :value="modelValue"
      type="text"
      :placeholder="placeholder"
      :aria-label="placeholder"
      class="bg-transparent border-none outline-none text-[13px] text-[var(--text)] placeholder-[var(--muted)] w-full min-w-0"
      @input="emit('update:modelValue', ($event.target as HTMLInputElement).value)"
    />
    <button
      v-if="modelValue"
      type="button"
      title="Limpar (Esc)"
      class="p-0.5 rounded-full text-[var(--muted)] hover:text-[var(--text)] shrink-0"
      @click.prevent="limpar"
    >
      <XMarkIcon class="w-3.5 h-3.5" />
    </button>
  </label>
</template>
