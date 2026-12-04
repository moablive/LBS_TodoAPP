<script setup lang="ts">
import MoneyLink from '@/components/money/MoneyLink.vue';
import { computed, onMounted, ref, shallowRef, watch } from 'vue';
import { refDebounced } from '@vueuse/core';
import {useRoute, useRouter} from '@/composables/money/useMoneyNav';
import { api } from '@/lib/money/api';
import LoanModal from '@/components/money/modals/LoanModal.vue';
import LoansDashboard from '@/components/money/loans/LoansDashboard.vue';
import { PaperClipIcon as Paperclip, CheckCircleIcon as CheckCircle2, ClockIcon as Clock } from '@heroicons/vue/24/outline';
import type { LoanSummaryResponse, LoanItem } from '@/lib/money/models';

const route = useRoute();
const router = useRouter();

const data = ref<LoanSummaryResponse | null>(null);
const loading = ref(true);
const tab = ref<'all' | 'given' | 'received' | 'fgts' | 'paid'>('all');
const search = ref('');
const debouncedSearch = refDebounced(search, 300);

// Modal state
const showModal = ref(false);
const loanToEdit = ref<LoanItem | null>(null);
const loans = shallowRef<LoanItem[]>([]);

const accounts = ref<import('@/lib/money/models').Account[]>([]);
const accountsMap = computed(() => new Map(accounts.value.map(a => [a.id, a])));

async function loadData() {
  loading.value = true;
  try {
    const [summaryData, accs] = await Promise.all([
      api.get<LoanSummaryResponse>('/loans/summary'),
      api.get<import('@/lib/money/models').Account[]>('/accounts').catch(() => [])
    ]);
    data.value = summaryData;
    loans.value = summaryData.items;
    accounts.value = accs;
  } finally {
    loading.value = false;
  }
}

onMounted(() => {
  loadData();
});

watch(() => route.params.type, (newType) => {
  if (newType === 'receber') tab.value = 'given';
  else if (newType === 'pagar') tab.value = 'received';
  else if (newType === 'fgts') tab.value = 'fgts';
  else if (newType === 'pagos') tab.value = 'paid';
  else tab.value = 'all';
}, { immediate: true });

const filteredItems = computed(() => {
  const term = debouncedSearch.value.trim().toLowerCase();
  return loans.value
    .filter((it) => {
      if (tab.value === 'paid') {
        if (it.status !== 'paid') return false;
      } else {
        // Empréstimos pagos saem das abas normais e ficam apenas na aba Pagos
        if (it.status === 'paid') return false;
        if (tab.value === 'given' && it.type !== 'given') return false;
        if (tab.value === 'received' && it.type !== 'received') return false;
        if (tab.value === 'fgts' && it.type !== 'fgts') return false;
      }
      if (term && !it.description.toLowerCase().includes(term)) return false;
      return true;
    })
    .sort((a, b) => new Date(b.date).getTime() - new Date(a.date).getTime());
});

const brl = (n: number) =>
  n.toLocaleString('pt-BR', { style: 'currency', currency: 'BRL' });

const formatDay = (iso: string) => {
  const d = new Date(`${iso.slice(0, 10)}T00:00:00Z`);
  const day = String(d.getUTCDate()).padStart(2, '0');
  const monthNum = String(d.getUTCMonth() + 1).padStart(2, '0');
  let monthName = d.toLocaleDateString('pt-BR', { month: 'long', timeZone: 'UTC' });
  monthName = monthName.charAt(0).toUpperCase() + monthName.slice(1);
  return `${day}/${monthNum} - ${monthName}`;
};

const groupedLoans = computed(() => {
  const map = new Map<string, LoanItem[]>();
  for (const item of filteredItems.value) {
    const day = item.date.slice(0, 10);
    if (!map.has(day)) map.set(day, []);
    map.get(day)!.push(item);
  }
  return [...map.entries()].sort((a, b) => (a[0] < b[0] ? 1 : -1));
});

const totalPaidAmount = computed(() => {
  return loans.value.filter(i => i.status === 'paid').reduce((acc, i) => acc + Number((i as any).expectedAmount || i.amount), 0);
});

function openCreateModal() {
  loanToEdit.value = null;
  showModal.value = true;
}

function openEditModal(item: LoanItem) {
  loanToEdit.value = item;
  showModal.value = true;
}

function onLoanSaved(status?: string) {
  loadData();
  if (status === 'paid' && tab.value !== 'paid' && tab.value !== 'all') {
    router.push('/emprestimos/pagos');
  }
}
</script>

<template>
    <!-- /emprestimos: painel com tudo junto -->
    <div v-if="tab === 'all'" class="mx-auto max-w-7xl px-6 py-8">
      <LoansDashboard :data="data" :loading="loading" @novo="openCreateModal" @abrir="openEditModal" />
    </div>

    <div v-else class="mx-auto max-w-7xl px-6 py-8 space-y-6">
      <header class="flex items-center justify-between gap-4 flex-wrap">
        <div>
          <MoneyLink to="/emprestimos" class="text-xs font-semibold text-m-muted hover:text-m-fg">← Painel de empréstimos</MoneyLink>
          <h1 class="text-2xl font-semibold tracking-tight">{{ tab === 'given' ? 'Vou receber' : tab === 'received' ? 'Vou pagar' : tab === 'fgts' ? 'Antecipei o FGTS' : tab === 'paid' ? 'Pagos' : 'Empréstimos' }}</h1>
          <p class="text-sm text-m-muted">{{ tab === 'given' ? 'O que eu emprestei e ainda vão me devolver.' : tab === 'received' ? 'O que eu pedi emprestado e ainda devo.' : tab === 'fgts' ? 'O que eu antecipei do saque-aniversário e o FGTS ainda vai quitar.' : tab === 'paid' ? 'Empréstimos já quitados.' : 'Quem me deve e quanto eu devo.' }}</p>
        </div>
        <div class="flex items-center gap-3">
          <button
            @click="openCreateModal"
            class="px-3 py-2 rounded-xl bg-m-accent text-white text-sm font-medium hover:bg-m-accent/90 transition-colors"
          >+ Novo Empréstimo</button>
        </div>
      </header>

      <!-- Main Panel Stats & Filters -->
      <main class="mny-card !p-0 overflow-hidden divide-y divide-m-surface-border mb-8">
        <!-- Panel Header / Stats -->
        <div class="p-4 bg-m-surface-raised/30 grid grid-cols-2 sm:grid-cols-6 gap-4">
          <div>
            <div class="text-[10px] uppercase tracking-wide text-m-muted">Ativos</div>
            <div v-if="loading" class="mny-skeleton h-6 w-12 mt-1" />
            <div v-else class="text-xl font-semibold tabular-nums">{{ data?.activeCount ?? 0 }}</div>
          </div>
          <div>
            <div class="text-[10px] uppercase tracking-wide text-m-muted">Pagos</div>
            <div v-if="loading" class="mny-skeleton h-6 w-12 mt-1" />
            <div v-else class="text-xl font-semibold tabular-nums">{{ data?.paidCount ?? 0 }}</div>
          </div>
          <div class="sm:text-right group relative">
            <div class="text-[10px] uppercase tracking-wide text-m-muted">Total Pago</div>
            <div v-if="loading" class="mny-skeleton h-6 w-24 mt-1 sm:ml-auto" />
            <div v-else class="text-xl font-semibold tabular-nums text-emerald-400">{{ brl(totalPaidAmount) }}</div>
          </div>
          <div class="sm:text-right group relative">
            <div class="text-[10px] uppercase tracking-wide text-m-muted">A Receber</div>
            <div v-if="loading" class="mny-skeleton h-6 w-24 mt-1 sm:ml-auto" />
            <div v-else class="text-xl font-semibold tabular-nums text-m-income">{{ brl(data?.totalActiveAmountGiven ?? 0) }}</div>
          </div>
          <div class="sm:text-right group relative">
            <div class="text-[10px] uppercase tracking-wide text-m-muted">A Pagar</div>
            <div v-if="loading" class="mny-skeleton h-6 w-24 mt-1 sm:ml-auto" />
            <div v-else class="text-xl font-semibold tabular-nums text-m-expense">{{ brl(data?.totalActiveAmountReceived ?? 0) }}</div>
          </div>
          <div class="sm:text-right group relative">
            <div class="text-[10px] uppercase tracking-wide text-m-muted">FGTS</div>
            <div v-if="loading" class="mny-skeleton h-6 w-24 mt-1 sm:ml-auto" />
            <div v-else class="text-xl font-semibold tabular-nums text-blue-400">{{ brl(data?.totalActiveAmountFGTS ?? 0) }}</div>
          </div>
        </div>

        <!-- Filters -->
        <div class="p-3 flex items-center gap-3 bg-m-surface-overlay/20">
          <input
            v-model="search"
            placeholder="Buscar empréstimo…"
            class="flex-1 min-w-[180px] bg-m-surface-overlay border border-m-surface-border rounded-xl px-3 py-2 text-sm
                   focus:outline-none focus:ring-2 focus:ring-m-accent/60"
          />
        </div>
      </main>

      <!-- List -->
      <section v-if="loading" class="space-y-4">
        <div v-for="i in 3" :key="i" class="mny-skeleton h-20 w-full rounded-2xl" />
      </section>

      <section v-else class="space-y-8">
        <div v-if="filteredItems.length === 0" class="py-16 flex flex-col items-center justify-center text-center bg-m-surface-raised border border-m-surface-border rounded-2xl">
          <p class="text-m-muted font-medium">Nenhum empréstimo encontrado.</p>
        </div>

        <div v-for="[day, list] in groupedLoans" :key="day" class="bg-m-surface-raised border border-m-surface-border rounded-xl overflow-hidden shadow-sm">
          <div class="flex justify-between items-center bg-m-surface-overlay/30 px-4 py-2 border-b border-m-surface-border">
            <span class="text-xs font-semibold text-m-muted capitalize">{{ formatDay(day) }}</span>
            <span class="tabular-nums font-bold text-xs text-m-muted">
              {{ brl(list.reduce((acc, r) => acc + Number((r as any).expectedAmount || r.amount), 0)) }}
            </span>
          </div>
          <div class="hidden sm:grid grid-cols-[1.5fr_2fr_1fr_0.5fr_1fr] gap-4 px-4 py-2 bg-m-surface-base border-b border-m-surface-border text-[10px] font-bold text-m-muted uppercase tracking-wider">
            <div>Banco</div>
            <div>Descrição</div>
            <div>Status</div>
            <div class="text-center">Comprovante</div>
            <div class="text-right">Valor</div>
          </div>
          <ul class="divide-y divide-m-surface-border/30">
            <li
              v-for="item in list"
              :key="item.id"
              v-memo="[item.id, item.status, item.amount, (item as any).expectedAmount, item.description, item.hasReceipt, item.hasPaymentReceipt]"
              class="px-4 py-3 grid grid-cols-[1fr_auto] sm:grid-cols-[1.5fr_2fr_1fr_0.5fr_1fr] items-center gap-4 transition-colors hover:bg-m-surface-overlay/30 cursor-pointer"
              @click="openEditModal(item)"
            >
              <!-- Mobile Left: Icon & Description -->
              <div class="flex sm:hidden items-center justify-start gap-3 min-w-0">
                <div class="h-8 w-8 rounded-lg border border-m-surface-border shrink-0 flex items-center justify-center bg-m-surface-base">
                  <svg v-if="item.type === 'given'" xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="text-m-income"><line x1="12" y1="19" x2="12" y2="5"></line><polyline points="5 12 12 5 19 12"></polyline></svg>
                  <svg v-else-if="item.type === 'received'" xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="text-m-expense"><line x1="12" y1="5" x2="12" y2="19"></line><polyline points="19 12 12 19 5 12"></polyline></svg>
                  <svg v-else xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="text-blue-400"><rect width="20" height="12" x="2" y="6" rx="2"/><path d="M12 12h.01M17 12h.01M7 12h.01"/></svg>
                </div>
                <span class="font-medium text-sm text-m-fg/90 truncate" :class="item.status === 'paid' ? 'line-through text-m-muted' : ''">{{ item.description }}</span>
              </div>

              <!-- Desktop Col 1: Banco (Icon + Account) -->
              <div class="hidden sm:flex items-center justify-start gap-2 min-w-0">
                <div class="h-6 w-6 rounded bg-m-surface-base border border-m-surface-border flex items-center justify-center shrink-0">
                  <img v-if="item.accountId && accountsMap.get(item.accountId)?.customIconUrl" :src="accountsMap.get(item.accountId)?.customIconUrl ?? undefined" class="w-4 h-4 rounded-sm object-contain" />
                  <svg v-else-if="item.type === 'given'" xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="text-m-income"><line x1="12" y1="19" x2="12" y2="5"></line><polyline points="5 12 12 5 19 12"></polyline></svg>
                  <svg v-else-if="item.type === 'received'" xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="text-m-expense"><line x1="12" y1="5" x2="12" y2="19"></line><polyline points="19 12 12 19 5 12"></polyline></svg>
                  <svg v-else xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="text-blue-400"><rect width="20" height="12" x="2" y="6" rx="2"/><path d="M12 12h.01M17 12h.01M7 12h.01"/></svg>
                </div>
                <span class="text-[10px] font-semibold uppercase text-m-muted tracking-wide truncate">{{ item.accountId && accountsMap.get(item.accountId) ? accountsMap.get(item.accountId)?.name : 'N/A' }}</span>
              </div>

              <!-- Desktop Col 2: Descrição -->
              <div class="hidden sm:flex items-center justify-start min-w-0">
                <span class="font-medium text-sm text-m-fg/90 truncate" :class="item.status === 'paid' ? 'line-through text-m-muted' : ''">{{ item.description }}</span>
              </div>
              
              <!-- Center: Status -->
              <div class="hidden sm:flex items-center justify-start min-w-0">
                <div 
                  class="flex items-center justify-center gap-1 text-[9px] uppercase tracking-wider font-bold px-1.5 py-0.5 rounded-md transition-opacity w-[72px] shrink-0"
                  :class="item.status === 'paid' ? 'bg-m-income/10 text-m-income border border-m-income/20' : 'bg-orange-500/10 text-orange-400 border border-orange-500/20'"
                >
                  <CheckCircle2 v-if="item.status === 'paid'" class="w-2.5 h-2.5" />
                  <Clock v-else class="w-2.5 h-2.5" />
                  {{ item.status === 'paid' ? 'Pago' : 'Aberto' }}
                </div>
              </div>

              <!-- Center: Doc -->
              <div class="hidden sm:flex items-center justify-center min-w-0">
                <div class="flex items-center gap-1.5 shrink-0">
                  <Paperclip
                    v-if="item.hasReceipt"
                    class="w-4 h-4 text-m-fg/50 hover:text-m-fg transition-colors shrink-0" 
                    title="Comprovante de Envio Anexado"
                  />
                  <Paperclip
                    v-if="item.hasPaymentReceipt"
                    class="w-4 h-4 text-emerald-400 hover:text-emerald-300 transition-colors shrink-0" 
                    title="Comprovante de Pagamento Anexado"
                  />
                </div>
              </div>

              <!-- Right: Amount -->
              <div class="hidden sm:flex flex-col items-end tabular-nums font-semibold text-sm text-right truncate" :class="item.status === 'paid' ? 'text-m-muted' : (item.type === 'given' ? 'text-m-income' : item.type === 'fgts' ? 'text-blue-400' : 'text-m-expense')">
                <div v-if="(item as any).expectedAmount && Number((item as any).expectedAmount) !== Number(item.amount)" class="text-[10px] text-m-muted line-through font-normal -mb-1">{{ brl(item.amount) }}</div>
                <div>{{ brl((item as any).expectedAmount && Number((item as any).expectedAmount) !== Number(item.amount) ? (item as any).expectedAmount : item.amount) }}</div>
              </div>

              <!-- Mobile view right side -->
              <div class="flex sm:hidden items-center justify-end gap-3 min-w-0 shrink-0">
                <div
                  class="flex flex-col items-end tabular-nums font-semibold text-sm text-right"
                  :class="item.status === 'paid' ? 'text-m-muted' : (item.type === 'given' ? 'text-m-income' : item.type === 'fgts' ? 'text-blue-400' : 'text-m-expense')"
                >
                  <div v-if="(item as any).expectedAmount && Number((item as any).expectedAmount) !== Number(item.amount)" class="text-[10px] text-m-muted line-through font-normal -mb-1">{{ brl(item.amount) }}</div>
                  <div>{{ brl((item as any).expectedAmount && Number((item as any).expectedAmount) !== Number(item.amount) ? (item as any).expectedAmount : item.amount) }}</div>
                </div>
                <div 
                  class="flex items-center justify-center gap-1 text-[9px] uppercase tracking-wider font-bold px-1.5 py-0.5 rounded-md transition-opacity w-[72px] shrink-0"
                  :class="item.status === 'paid' ? 'bg-m-income/10 text-m-income border border-m-income/20' : 'bg-orange-500/10 text-orange-400 border border-orange-500/20'"
                >
                  <CheckCircle2 v-if="item.status === 'paid'" class="w-2.5 h-2.5" />
                  <Clock v-else class="w-2.5 h-2.5" />
                  {{ item.status === 'paid' ? 'Pago' : 'Aberto' }}
                </div>
              </div>
            </li>
          </ul>
        </div>
      </section>
    </div>

    <!-- Modal -->
    <LoanModal
      v-model:show="showModal"
      :loanToEdit="loanToEdit"
            @saved="onLoanSaved"
      @deleted="loadData"
    />
</template>
