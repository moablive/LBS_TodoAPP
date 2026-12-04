<script setup lang="ts">
import type { Account } from '@/lib/money/models';
import { ref, shallowRef, onMounted, computed } from 'vue';
import { XMarkIcon as X, ArrowTrendingUpIcon as TrendingUp, ArrowDownTrayIcon as Download, ArrowUpTrayIcon as Upload } from '@heroicons/vue/24/outline';
import Modal from '@/components/money/modals/Modal.vue';
import { api } from '@/lib/money/api';
import { useMoneyInvestmentsStore } from '@/stores/money/investments';
import {
  Chart as ChartJS,
  CategoryScale,
  LinearScale,
  PointElement,
  LineElement,
  Title,
  Tooltip,
  Filler,
  type ChartOptions
} from 'chart.js';
import { Line } from 'vue-chartjs';

ChartJS.register(
  CategoryScale,
  LinearScale,
  PointElement,
  LineElement,
  Title,
  Tooltip,
  Filler
);

const props = defineProps<{
  investment: any;
}>();

const emit = defineEmits(['close']);

const store = useMoneyInvestmentsStore();
const isSubmitting = ref(false);
const errorMsg = ref('');

const chartData = shallowRef<{ date: string; value: number }[]>([]);
const currentBalance = ref(0);
const yieldTotal = ref(0);

const actionType = ref<'deposit' | 'withdraw'>('deposit');
const amount = ref('');
const accounts = ref<Account[]>([]);
const accountId = ref('');

const normalAccounts = computed(() => accounts.value.filter(a => a.type !== 'credit_card'));
const creditCardAccounts = computed(() => accounts.value.filter(a => a.type === 'credit_card'));

const loadChart = async () => {
  try {
    const res = await api.get<{ chart: { date: string; value: number }[]; currentBalance: number; yieldTotal: number }>(`/investments/${props.investment.id}/chart`);
    chartData.value = res.chart;
    currentBalance.value = res.currentBalance;
    yieldTotal.value = res.yieldTotal;
  } catch (err) {
    console.error(err);
  }
};

onMounted(async () => {
  accounts.value = await api.get<Account[]>('/accounts');
  await loadChart();
});

const formatMoney = (val: number) => {
  return new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' }).format(val);
};

const chartDatasetData = computed(() => {
  return {
    labels: chartData.value.map(d => {
      const date = new Date(d.date);
      return `${date.getDate().toString().padStart(2, '0')}/${(date.getMonth() + 1).toString().padStart(2, '0')}`;
    }),
    datasets: [{
      label: 'Saldo',
      data: chartData.value.map(d => d.value),
      borderColor: '#10b981',
      backgroundColor: '#10b9811a',
      fill: true,
      tension: 0.4,
      pointRadius: 0,
      pointHoverRadius: 6,
      borderWidth: 2,
    }]
  };
});

const chartOptions = computed<ChartOptions<'line'>>(() => ({
  responsive: true,
  maintainAspectRatio: false,
  interaction: {
    mode: 'index',
    intersect: false,
  },
  plugins: {
    legend: { display: false },
    tooltip: {
      callbacks: {
        label: (ctx) => `${ctx.dataset.label}: ${formatMoney(ctx.raw as number)}`
      }
    }
  },
  scales: {
    x: {
      grid: { color: 'rgba(255,255,255,0.05)', tickLength: 0 },
      ticks: { color: '#9ca3af' },
      border: { display: false }
    },
    y: {
      grid: { color: '#374151' },
      ticks: {
        color: '#9ca3af',
        callback: (val) => formatMoney(val as number)
      },
      border: { display: false }
    }
  }
}));

const submitAction = async () => {
  if (!amount.value || Number(amount.value) <= 0) return;
  
  try {
    isSubmitting.value = true;
    errorMsg.value = '';
    
    if (actionType.value === 'deposit') {
      await store.depositToPiggyBank(props.investment.id, Number(amount.value), accountId.value || undefined);
    } else {
      await store.withdrawFromPiggyBank(props.investment.id, Number(amount.value), accountId.value || undefined);
    }
    
    amount.value = '';
    await loadChart();
  } catch (e: any) {
    errorMsg.value = e.message || 'Erro ao processar transação';
  } finally {
    isSubmitting.value = false;
  }
};
</script>

<template>
  <Modal :open="true" @close="$emit('close')">
    <div class="w-full max-w-2xl bg-m-surface-base rounded-2xl shadow-xl overflow-hidden flex flex-col max-h-[90dvh]">
      <div class="px-6 py-4 border-b border-m-surface-border flex items-center justify-between shrink-0">
        <h2 class="text-xl font-semibold text-m-fg flex items-center gap-2">
          💰 {{ props.investment.name }}
        </h2>
        <button
          @click="$emit('close')"
          class="p-2 text-m-muted hover:bg-m-surface-overlay rounded-full transition-colors"
        >
          <X class="w-5 h-5" />
        </button>
      </div>

      <div class="p-6 overflow-y-auto space-y-6">
        <!-- Resumo -->
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-4">
          <div class="p-4 bg-m-surface-raised border border-m-surface-border rounded-xl">
            <p class="text-sm text-m-muted mb-1">Saldo Total</p>
            <p class="text-2xl font-bold text-m-fg ">{{ formatMoney(currentBalance) }}</p>
          </div>
          <div class="p-4 bg-m-primary border border-m-primary rounded-xl">
            <p class="text-sm text-m-primary mb-1">Rendimento (Total)</p>
            <p class="text-2xl font-bold text-m-primary flex items-center gap-2">
              <TrendingUp class="w-5 h-5" />
              +{{ formatMoney(yieldTotal) }}
            </p>
          </div>
        </div>

        <!-- Gráfico -->
        <div class="p-4 bg-m-surface-raised border border-m-surface-border rounded-xl">
          <h3 class="text-sm font-medium text-m-muted mb-4">Evolução do Patrimônio</h3>
          <div class="h-64">
            <Line
              v-if="chartData.length > 0"
              :data="chartDatasetData"
              :options="chartOptions"
              class="h-full w-full"
            />
            <div v-else class="h-full flex items-center justify-center text-m-muted">
              Carregando gráfico...
            </div>
          </div>
        </div>

        <!-- Ações -->
        <div class="p-4 bg-m-surface-raised border border-m-surface-border rounded-xl">
          <div class="flex gap-2 mb-4">
            <button
              @click="actionType = 'deposit'"
              :class="[
                'flex-1 py-2 text-sm font-medium rounded-lg transition-colors flex justify-center items-center gap-2',
                actionType === 'deposit' 
                  ? 'bg-m-primary text-white' 
                  : 'bg-m-surface-border text-m-muted hover:bg-m-surface-overlay'
              ]"
            >
              <Download class="w-4 h-4" /> Guardar
            </button>
            <button
              @click="actionType = 'withdraw'"
              :class="[
                'flex-1 py-2 text-sm font-medium rounded-lg transition-colors flex justify-center items-center gap-2',
                actionType === 'withdraw' 
                  ? 'bg-m-primary text-white' 
                  : 'bg-m-surface-border text-m-muted hover:bg-m-surface-overlay'
              ]"
            >
              <Upload class="w-4 h-4" /> Resgatar
            </button>
          </div>

          <div v-if="errorMsg" class="mb-4 p-3 bg-red-50 text-red-600 rounded-lg text-sm">
            {{ errorMsg }}
          </div>

          <form @submit.prevent="submitAction" class="space-y-4">
            <div class="grid grid-cols-2 gap-4">
              <div>
                <label class="block text-sm font-medium text-m-muted mb-1">Valor (R$)</label>
                <input
                  v-model="amount"
                  type="number"
                  step="any"
                  min="0.01"
                  required
                  placeholder="0,00"
                  class="w-full px-3 py-2 bg-m-surface-base border border-m-surface-border rounded-lg focus:outline-none focus:ring-2 focus:ring-m-primary"
                />
              </div>
              <div>
                <label class="block text-sm font-medium text-m-muted mb-1">Conta de Origem/Destino</label>
                <select
                  v-model="accountId"
                  class="w-full px-3 py-2 bg-m-surface-base border border-m-surface-border rounded-lg focus:outline-none focus:ring-2 focus:ring-m-primary"
                >
                  <option value="">Nenhuma conta (Saldo avulso)</option>
                  <optgroup label="Contas" v-if="normalAccounts.length > 0">
                    <option v-for="acc in normalAccounts" :key="acc.id" :value="acc.id">
                      {{ acc.name }} ({{ formatMoney(parseFloat(acc.currentBalance)) }})
                    </option>
                  </optgroup>
                  <optgroup label="Cartões de Crédito" v-if="creditCardAccounts.length > 0">
                    <option v-for="acc in creditCardAccounts" :key="acc.id" :value="acc.id">
                      {{ acc.name }} ({{ formatMoney(parseFloat(acc.currentBalance)) }})
                    </option>
                  </optgroup>
                </select>
              </div>
            </div>
            
            <button
              type="submit"
              :disabled="isSubmitting || !amount"
              class="w-full py-2 bg-m-primary hover:bg-m-primary disabled:opacity-50 text-white font-medium rounded-lg transition-colors"
            >
              Confirmar {{ actionType === 'deposit' ? 'Depósito' : 'Resgate' }}
            </button>
          </form>
        </div>
      </div>
    </div>
  </Modal>
</template>
