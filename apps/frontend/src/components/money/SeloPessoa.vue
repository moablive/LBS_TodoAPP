<script setup lang="ts">
import { computed } from 'vue';
import { useMoneyEmpresasStore } from '@/stores/money/empresas';

// Selo PF/PJ da conta (05/11/2026, pedido do dono): conta ligada a uma empresa é PJ, sem empresa é PF (pessoal).
// `sobreCor`: mesmas cores (PJ roxo, PF azul) em fundo sólido, para aparecer sobre o cartão já pintado (Meus Cartões do painel).
const props = defineProps<{ empresaId?: string | null; sobreCor?: boolean }>();
const empresas = useMoneyEmpresasStore();
const pj = computed(() => Boolean(props.empresaId));
const titulo = computed(() => (pj.value ? `Pessoa jurídica — ${empresas.nomeDe(props.empresaId!)}` : 'Pessoa física (pessoal)'));
</script>

<template>
  <span
    :title="titulo"
    class="shrink-0 text-[9px] font-bold tracking-wider px-1.5 py-0.5 rounded-md border"
    :class="sobreCor
      ? (pj ? 'bg-violet-600 text-white border-white/60 shadow-sm' : 'bg-sky-600 text-white border-white/60 shadow-sm')
      : (pj ? 'bg-violet-500/15 text-violet-500 border-violet-500/30' : 'bg-sky-500/10 text-sky-500 border-sky-500/25')"
  >{{ pj ? 'PJ' : 'PF' }}</span>
</template>
