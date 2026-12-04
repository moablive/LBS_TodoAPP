<script setup lang="ts">
import { computed, onMounted, ref, shallowRef } from 'vue';
import { api } from '@/lib/money/api';
import NewAccountModal from '@/components/money/modals/NewAccountModal.vue';
import PayInvoiceModal from '@/components/money/modals/PayInvoiceModal.vue';
import LinkTransactionModal from '@/components/money/modals/LinkTransactionModal.vue';
import SeloPessoa from '@/components/money/SeloPessoa.vue';
import BarraLimite from '@/components/money/BarraLimite.vue';
import { fundoCartao } from '@/lib/money/utils/limite';
import { useMoneyEmpresasStore } from '@/stores/money/empresas';
import { useConfirmDialog } from '@/composables/money/useConfirmDialog';

const { confirm } = useConfirmDialog();
import type { Account, Category } from '@/lib/money/models';

const items = shallowRef<Account[]>([]);
const categories = shallowRef<Category[]>([]);
const loading = ref(true);
const showCreate = ref(false);
const showPayInvoice = ref(false);
const showLinkTransaction = ref(false);
const editingAccount = ref<Account | null>(null);
const payingAccount = ref<Account | null>(null);
const linkingAccount = ref<Account | null>(null);

const categoriesMap = computed(() => new Map(categories.value.map(c => [c.id, c])));

function editAccount(a: Account) {
  editingAccount.value = a;
  showCreate.value = true;
}

function payInvoice(a: Account) {
  payingAccount.value = a;
  showPayInvoice.value = true;
}

function linkInvoicePayment(a: Account) {
  linkingAccount.value = a;
  showLinkTransaction.value = true;
}

async function reload() {
  loading.value = true;
  try {
    const [data, cats] = await Promise.all([
      api.get<Account[]>('/accounts'),
      api.get<Category[]>('/categories'),
    ]);
    items.value = data.filter(a => a.type === 'credit_card');
    categories.value = cats;
  } finally {
    loading.value = false;
  }
}

async function remove(id: string) {
  if (!(await confirm('Remover esta conta? Transações vinculadas perderão a referência.'))) return;
  await api.delete(`/accounts/${id}`);
  await reload();
}

onMounted(reload);

// O selo PF/PJ cita a empresa no title e na linha de baixo (05/11/2026, igual à tela Contas).
const empresasStore = useMoneyEmpresasStore();
onMounted(() => {
  empresasStore.fetchEmpresas().catch(() => {});
});

const brl = (n: number | string) =>
  Number(n).toLocaleString('pt-BR', { style: 'currency', currency: 'BRL' });

const totalBalance = computed(() =>
  items.value.reduce((acc, a) => acc + Math.abs(Number(a.currentBalance)), 0),
);

const totalLimit = computed(() =>
  items.value.reduce((acc, a) => acc + (Number(a.creditLimit) || 0), 0),
);


</script>

<template>
    <div class="mx-auto max-w-7xl px-6 py-8 space-y-6">
      <header class="flex items-center justify-between gap-4 flex-wrap">
        <div>
          <h1 class="text-2xl font-semibold tracking-tight">Cartões de Crédito</h1>
          <p class="text-sm text-m-muted">Gerencie seus cartões, faturas e limites.</p>
        </div>
        <button
          class="px-3 py-2 rounded-xl bg-m-accent text-white text-sm font-medium"
          @click="showCreate = true"
        >+ Novo Cartão</button>
      </header>

      <!-- Total balance card -->
      <section class="mny-card flex items-center justify-between gap-4">
        <div>
          <div class="text-xs uppercase tracking-wide text-m-muted">Faturas Abertas (Usado)</div>
          <div class="mt-1 text-3xl font-semibold tabular-nums text-m-expense">{{ brl(totalBalance) }}</div>
          <div class="text-sm text-m-muted mt-1">Limite Total: {{ brl(totalLimit) }}</div>
        </div>
        <div class="text-right text-sm text-m-muted">
          <div>{{ items.length }} {{ items.length === 1 ? 'cartão' : 'cartões' }}</div>
        </div>
      </section>

      <section v-if="loading" class="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
        <div v-for="i in 6" :key="i" class="mny-skeleton h-24 w-full" />
      </section>

      <section v-else-if="items.length === 0" class="mny-card text-center py-12 text-m-muted">
        Nenhum cartão cadastrado ainda.
        <div class="mt-3">
          <button class="px-3 py-2 rounded-xl bg-m-accent text-white text-sm font-medium"
                  @click="showCreate = true">Adicionar primeiro cartão</button>
        </div>
      </section>

      <section v-else class="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
        <article
          v-for="a in items"
          :key="a.id"
          v-memo="[a.id, a.currentBalance, a.creditLimit, a.name, a.customIconUrl, a.type, a.empresaId, empresasStore.items.length]"
          class="border rounded-xl p-3 px-4 flex items-center gap-3 group cursor-pointer hover:brightness-95 transition-colors"
          :class="fundoCartao(a.currentBalance, a.creditLimit)"
          @click="editAccount(a)"
        >
          <img
            :src="a.customIconUrl || '/banks/generic.svg'"
            :alt="a.name"
            class="h-10 w-10 rounded-xl shrink-0 border border-m-surface-border"
          />
          <div class="min-w-0 flex-1 flex flex-col justify-center">
            <!-- Nome com o selo PF/PJ (05/11/2026); vencimento e empresa na linha de baixo, para o nome não sumir em "Mercado P…". -->
            <div class="flex items-center gap-2 min-w-0">
              <div class="font-medium text-sm truncate">{{ a.name }}</div>
              <SeloPessoa :empresa-id="a.empresaId" />
            </div>
            <div class="mt-0.5 flex items-center gap-1.5 min-w-0 text-[10px] text-m-muted uppercase font-semibold tracking-wide">
              <span v-if="a.closingDay" class="shrink-0">Vence dia {{ a.dueDay || a.closingDay }}</span>
              <span v-if="a.empresaId" class="truncate">· {{ empresasStore.nomeDe(a.empresaId) }}</span>
            </div>
            
            <BarraLimite v-if="a.creditLimit && Number(a.creditLimit) > 0" class="mt-2" :usado="Number(a.currentBalance)" :limite="Number(a.creditLimit)" />
            
            <div class="mt-1 flex justify-between items-center w-full">
              <template v-if="a.creditLimit && Number(a.creditLimit) > 0">
                <!-- Grande = disponível para gastar; a fatura fica pequena (05/11/2026, pedido do dono). -->
                <div class="text-base font-semibold tabular-nums" :class="Number(a.creditLimit) - Math.abs(Number(a.currentBalance)) < 0 ? 'text-m-expense' : ''">
                  <span class="text-[10px] font-semibold uppercase tracking-wide text-m-muted mr-1">Disponível</span>{{ brl(Number(a.creditLimit) - Math.abs(Number(a.currentBalance))) }}
                </div>
                <div class="text-[10px] text-m-muted tabular-nums">Fatura: <span class="text-m-expense font-semibold">{{ brl(Math.abs(Number(a.currentBalance))) }}</span></div>
              </template>
              <div v-else class="text-base font-semibold tabular-nums text-m-expense">{{ brl(Math.abs(Number(a.currentBalance))) }}</div>
            </div>
          </div>
          <div class="flex items-center gap-2 opacity-0 group-[.hover]:opacity-100 group-hover:opacity-100 transition-opacity">
            <button
              class="bg-m-accent/15 text-m-accent hover:bg-m-accent hover:text-white text-[10px] font-bold uppercase tracking-wider px-2 py-1.5 rounded-lg transition-colors"
              title="Pagar Fatura"
              @click.stop="payInvoice(a)"
            >
              Pagar Fatura
            </button>
            <button
              class="text-m-muted hover:text-m-accent p-1.5 rounded-lg shrink-0"
              title="Vincular Lançamento do Livro Caixa"
              @click.stop="linkInvoicePayment(a)"
            >
              <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/>
                <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>
              </svg>
            </button>
            <button
              class="text-m-muted hover:text-m-expense p-1.5 rounded-lg shrink-0"
              title="Remover"
              @click.stop="remove(a.id)"
            >
              <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M6 18L18 6M6 6l12 12" />
              </svg>
            </button>
          </div>
        </article>
      </section>
    </div>

    <NewAccountModal
      v-model:open="showCreate"
      :account="editingAccount"
      @update:open="val => { if (!val) editingAccount = null; }"
      @created="reload"
    />

    <PayInvoiceModal
      v-model:open="showPayInvoice"
      :creditCard="payingAccount"
      @update:open="val => { if (!val) payingAccount = null; }"
      @paid="reload"
    />

    <LinkTransactionModal
      v-if="showLinkTransaction"
      v-model:open="showLinkTransaction"
      :creditCard="linkingAccount"
      :categoriesMap="categoriesMap"
      @update:open="val => { if (!val) linkingAccount = null; }"
      @linked="reload"
    />
</template>
