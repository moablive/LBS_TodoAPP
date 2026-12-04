<script setup lang="ts">
import { ref, onMounted } from 'vue';
import InvestmentModal from '@/components/money/modals/InvestmentModal.vue';
import { useConfirmDialog } from '@/composables/money/useConfirmDialog';

const { confirm } = useConfirmDialog();
import { defineAsyncComponent } from 'vue';
const PiggyBankDetails = defineAsyncComponent(() => import('@/components/money/modals/PiggyBankDetails.vue'));
import { useMoneyInvestmentsStore } from '@/stores/money/investments';
import { PlusIcon as Plus, ArrowTrendingUpIcon as TrendingUp, ArrowTrendingDownIcon as TrendingDown, WalletIcon as Wallet, PencilSquareIcon as Edit2, TrashIcon as Trash2 } from '@heroicons/vue/24/outline';

const store = useMoneyInvestmentsStore();
const isModalOpen = ref(false);
const editingInvestment = ref<any>(null);
const activePiggyBank = ref<any>(null);

const openPiggyBank = (inv: any) => {
  activePiggyBank.value = inv;
};

onMounted(() => {
  store.fetchInvestments();
});

const formatMoney = (value: number) => {
  return new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' }).format(value);
};

const openNewModal = () => {
  editingInvestment.value = null;
  isModalOpen.value = true;
};

const openEditModal = (inv: any) => {
  editingInvestment.value = inv;
  isModalOpen.value = true;
};

const deleteInvestment = async (id: string) => {
  if (await confirm('Tem certeza que deseja remover este investimento?')) {
    await store.deleteInvestment(id);
  }
};

const getTypeLabel = (type: string) => {
  const types: Record<string, string> = {
    stock: 'Ação',
    crypto: 'Criptomoeda',
    fixed_income: 'Renda Fixa',
    fund: 'Fundo',
    other: 'Outro',
  };
  return types[type] || type;
};
</script>

<template>
    <div class="max-w-5xl mx-auto space-y-6">
      <header class="flex items-center justify-between">
        <div>
          <h1 class="text-2xl font-bold text-m-fg ">Investimentos</h1>
          <p class="text-m-muted text-sm mt-1">Gerencie sua carteira de aplicações</p>
        </div>
        <button
          @click="openNewModal"
          class="inline-flex items-center gap-2 bg-m-primary hover:bg-m-primary text-white px-4 py-2 rounded-lg font-medium transition-colors"
        >
          <Plus class="w-5 h-5" />
          <span>Novo Investimento</span>
        </button>
      </header>

      <div v-if="store.isLoading" class="text-center py-12">
        <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-m-primary mx-auto"></div>
      </div>

      <template v-else>
        <!-- Resumo -->
        <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
          <div class="bg-m-surface-raised border border-m-surface-border p-4 rounded-xl shadow-sm">
            <div class="flex items-center gap-2 text-m-muted mb-2">
              <Wallet class="w-4 h-4" />
              <h3 class="text-sm font-medium">Valor Investido</h3>
            </div>
            <p class="text-2xl font-bold text-m-fg ">
              {{ formatMoney(store.summary.totalInvested) }}
            </p>
          </div>

          <div class="bg-m-surface-raised border border-m-surface-border p-4 rounded-xl shadow-sm">
            <div class="flex items-center gap-2 text-m-muted mb-2">
              <TrendingUp class="w-4 h-4" />
              <h3 class="text-sm font-medium">Valor Atual</h3>
            </div>
            <p class="text-2xl font-bold text-m-fg ">
              {{ formatMoney(store.summary.currentTotal) }}
            </p>
          </div>

          <div class="bg-m-surface-raised border border-m-surface-border p-4 rounded-xl shadow-sm">
            <div class="flex items-center gap-2 text-m-muted mb-2">
              <span class="text-sm font-medium">Lucro/Prejuízo</span>
            </div>
            <p
              class="text-2xl font-bold"
              :class="store.summary.profitLoss >= 0 ? 'text-green-600 ' : 'text-red-600 '"
            >
              {{ formatMoney(store.summary.profitLoss) }}
            </p>
          </div>

          <div class="bg-m-surface-raised border border-m-surface-border p-4 rounded-xl shadow-sm">
            <div class="flex items-center gap-2 text-m-muted mb-2">
              <span class="text-sm font-medium">Variação</span>
            </div>
            <div class="flex items-center gap-1 text-2xl font-bold"
              :class="store.summary.percentage >= 0 ? 'text-green-600 ' : 'text-red-600 '"
            >
              <TrendingUp v-if="store.summary.percentage >= 0" class="w-5 h-5" />
              <TrendingDown v-else class="w-5 h-5" />
              <span>{{ store.summary.percentage.toFixed(2) }}%</span>
            </div>
          </div>
        </div>

        <!-- Lista -->
        <div class="bg-m-surface-raised border border-m-surface-border rounded-xl overflow-hidden shadow-sm mt-6">
          <div class="overflow-x-auto">
            <table class="w-full text-sm text-left">
              <thead class="text-xs text-m-muted bg-m-surface-overlay uppercase">
                <tr>
                  <th class="px-4 py-2 font-medium">Ativo</th>
                  <th class="px-4 py-2 font-medium text-right">Qtd</th>
                  <th class="px-4 py-2 font-medium text-right">Investido</th>
                  <th class="px-4 py-2 font-medium text-right">Atual</th>
                  <th class="px-4 py-2 font-medium text-right">Variação</th>
                  <th class="px-4 py-2 font-medium text-center">Ações</th>
                </tr>
              </thead>
              <tbody>
                <tr v-if="store.items.length === 0">
                  <td colspan="6" class="px-6 py-8 text-center text-m-muted">
                    Nenhum investimento cadastrado.
                  </td>
                </tr>
                <tr
                  v-for="inv in store.items"
                  :key="inv.id"
                  class="border-b border-m-surface-border last:border-0 hover:bg-m-surface-overlay transition-colors"
                >
                  <td class="px-4 py-2.5">
                    <div class="font-medium text-m-fg ">{{ inv.name }}</div>
                    <div class="text-xs text-m-muted">{{ getTypeLabel(inv.type) }}</div>
                  </td>
                  <td class="px-4 py-2.5 text-right">
                    {{ Number(inv.quantity).toLocaleString('pt-BR') }}
                  </td>
                  <td class="px-4 py-2.5 text-right">
                    {{ formatMoney(Number(inv.quantity) * Number(inv.buyPrice)) }}
                  </td>
                  <td class="px-4 py-2.5 text-right font-medium">
                    {{ formatMoney(Number(inv.quantity) * Number(inv.currentPrice)) }}
                  </td>
                  <td class="px-4 py-2.5 text-right">
                    <span
                      :class="(Number(inv.currentPrice) - Number(inv.buyPrice)) >= 0 ? 'text-green-600 ' : 'text-red-600 '"
                      class="font-medium inline-flex items-center gap-1"
                    >
                      {{ ((Number(inv.currentPrice) - Number(inv.buyPrice)) / Number(inv.buyPrice) * 100).toFixed(2) }}%
                    </span>
                  </td>
                  <td class="px-4 py-2.5">
                    <div class="flex items-center justify-center gap-2">
                      <button v-if="inv.type === 'fixed_income'" @click="openPiggyBank(inv)" class="p-1.5 text-m-muted hover:text-green-600 hover:bg-green-50 rounded-md transition-colors" title="Detalhes do Cofrinho">
                        <TrendingUp class="w-4 h-4" />
                      </button>
                      <button @click="openEditModal(inv)" class="p-1.5 text-m-muted hover:text-m-primary hover:bg-m-primary rounded-md transition-colors" title="Editar">
                        <Edit2 class="w-4 h-4" />
                      </button>
                      <button @click="deleteInvestment(inv.id)" class="p-1.5 text-m-muted hover:text-red-600 hover:bg-red-50 rounded-md transition-colors" title="Excluir">
                        <Trash2 class="w-4 h-4" />
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </template>

      <InvestmentModal
        v-if="isModalOpen"
        :investment="editingInvestment"
        @close="isModalOpen = false"
      />

      <PiggyBankDetails
        v-if="activePiggyBank"
        :investment="activePiggyBank"
        @close="activePiggyBank = null"
      />
    </div>
</template>
