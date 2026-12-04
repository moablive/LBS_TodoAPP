<script setup lang="ts">
import { computed, onMounted, ref, useId, watch } from 'vue';
import type { Empresa, EmpresaResumo } from '@/lib/money/models';
import Modal from '@/components/money/modals/Modal.vue';
import { useConfirmDialog } from '@/composables/money/useConfirmDialog';
import { useMoneyEmpresasStore } from '@/stores/money/empresas';

/**
 * Empresas do dono (Moab Corp, Astral Wave, Conselho Ômega…): resumo do mês
 * por empresa e cadastro. A holding mostra também o consolidado (ela + filhas).
 * Doc: "Projeto - MoneyAPP ／ Empresas e agente financeiro" (pasta awldocs do Drive).
 */
const { confirm } = useConfirmDialog();
const store = useMoneyEmpresasStore();
const formId = useId();

const mesAtual = () => new Date().toLocaleDateString('en-CA', { timeZone: 'America/Sao_Paulo' }).slice(0, 7);
const month = ref(mesAtual());
const linhas = ref<EmpresaResumo[]>([]);
const loading = ref(true);
const erro = ref<string | null>(null);

async function reload() {
  loading.value = true;
  erro.value = null;
  try {
    const [, res] = await Promise.all([store.fetchEmpresas(true), store.resumo(month.value)]);
    linhas.value = res.empresas;
  } catch {
    erro.value = 'Não foi possível carregar o resumo das empresas.';
  } finally {
    loading.value = false;
  }
}
onMounted(reload);
watch(month, reload);

function mudarMes(delta: number) {
  const [y, m] = month.value.split('-').map(Number);
  const d = new Date(Date.UTC(y!, m! - 1 + delta, 1));
  month.value = `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}`;
}
const mesLabel = computed(() => {
  const [y, m] = month.value.split('-').map(Number);
  return new Date(y!, m! - 1, 1).toLocaleDateString('pt-BR', { month: 'long', year: 'numeric' });
});

const brl = (n: number | string) => Number(n).toLocaleString('pt-BR', { style: 'currency', currency: 'BRL' });

/** Todas as descendentes de uma empresa (filhas, netas…). */
function descendentes(id: string): string[] {
  const filhas = store.items.filter((e) => e.parentId === id).map((e) => e.id);
  return filhas.flatMap((f) => [f, ...descendentes(f)]);
}

type Cartao = EmpresaResumo & { cor: string | null; logo: string | null; maeNome: string | null; consolidado: EmpresaResumo | null };

const CAMPOS = ['receitas', 'despesas', 'resultado', 'pendentesReceber', 'pendentesPagar', 'saldoContas'] as const;

const cartoes = computed<Cartao[]>(() =>
  // O pessoal não é empresa: não ganha cartão aqui (fica nas outras telas).
  linhas.value.filter((l) => l.empresaId).map((l) => {
    const emp = l.empresaId ? store.porId.get(l.empresaId) : undefined;
    let consolidado: EmpresaResumo | null = null;
    if (l.empresaId) {
      const ids = descendentes(l.empresaId);
      if (ids.length > 0) {
        const grupo = linhas.value.filter((x) => x.empresaId === l.empresaId || (x.empresaId && ids.includes(x.empresaId)));
        consolidado = { ...l, qtdPendentes: 0, qtdContas: 0 };
        for (const c of CAMPOS) consolidado[c] = grupo.reduce((acc, x) => acc + Number(x[c]), 0).toFixed(2);
        consolidado.qtdPendentes = grupo.reduce((acc, x) => acc + x.qtdPendentes, 0);
        consolidado.qtdContas = grupo.reduce((acc, x) => acc + x.qtdContas, 0);
      }
    }
    return {
      ...l,
      cor: emp?.cor ?? null,
      logo: emp?.logo ?? null,
      maeNome: emp?.parentId ? store.nomeDe(emp.parentId) : null,
      consolidado,
    };
  }),
);

// ---------- cadastro ----------
const showForm = ref(false);
const editando = ref<Empresa | null>(null);
const nome = ref('');
const cnpj = ref('');
const cor = ref('#a3e635');
const logo = ref<string | null>(null);
const entradaLogo = ref<HTMLInputElement | null>(null);
const parentId = ref<string | null>(null);
const salvando = ref(false);
const erroForm = ref<string | null>(null);

const maesPossiveis = computed(() => {
  if (!editando.value) return store.items;
  const proibidas = new Set([editando.value.id, ...descendentes(editando.value.id)]);
  return store.items.filter((e) => !proibidas.has(e.id));
});

function abrirNova() {
  editando.value = null;
  nome.value = '';
  cnpj.value = '';
  cor.value = '#a3e635';
  logo.value = null;
  parentId.value = null;
  erroForm.value = null;
  showForm.value = true;
}
function abrirEdicao(id: string | null) {
  const e = id ? store.porId.get(id) : undefined;
  if (!e) return;
  editando.value = e;
  nome.value = e.nome;
  cnpj.value = e.cnpj ?? '';
  cor.value = e.cor ?? '#a3e635';
  logo.value = e.logo ?? null;
  parentId.value = e.parentId;
  erroForm.value = null;
  showForm.value = true;
}

const LADO_LOGO = 256;

/** Reduz o logo para caber em 256 px (sem cortar: mantém a proporção) em WebP, antes de subir. */
function reduzLogo(arquivo: File): Promise<string> {
  return new Promise((ok, falha) => {
    const url = URL.createObjectURL(arquivo);
    const img = new Image();
    img.onload = () => {
      URL.revokeObjectURL(url);
      const escala = Math.min(1, LADO_LOGO / Math.max(img.naturalWidth, img.naturalHeight));
      const c = document.createElement('canvas');
      c.width = Math.max(1, Math.round(img.naturalWidth * escala));
      c.height = Math.max(1, Math.round(img.naturalHeight * escala));
      const ctx = c.getContext('2d');
      if (!ctx) return falha(new Error('canvas'));
      ctx.imageSmoothingQuality = 'high';
      ctx.drawImage(img, 0, 0, c.width, c.height);
      const webp = c.toDataURL('image/webp', 0.9);
      ok(webp.startsWith('data:image/webp') ? webp : c.toDataURL('image/png'));
    };
    img.onerror = () => { URL.revokeObjectURL(url); falha(new Error('imagem')); };
    img.src = url;
  });
}

async function escolherLogo(e: Event) {
  const input = e.target as HTMLInputElement;
  const arquivo = input.files?.[0];
  input.value = '';
  if (!arquivo) return;
  erroForm.value = null;
  if (!arquivo.type.startsWith('image/')) {
    erroForm.value = 'Escolha uma imagem.';
    return;
  }
  try {
    logo.value = await reduzLogo(arquivo);
  } catch {
    erroForm.value = 'Não deu para ler essa imagem. Tente outra.';
  }
}

async function salvar() {
  if (!nome.value.trim()) {
    erroForm.value = 'Dê um nome para a empresa.';
    return;
  }
  salvando.value = true;
  erroForm.value = null;
  const payload = {
    nome: nome.value.trim(),
    cnpj: cnpj.value.trim() || null,
    cor: cor.value || null,
    logo: logo.value,
    parentId: parentId.value,
  };
  try {
    if (editando.value) await store.atualizar(editando.value.id, payload);
    else await store.criar(payload);
    showForm.value = false;
    await reload();
  } catch (err: any) {
    const codigo = err?.body?.error;
    erroForm.value =
      codigo === 'empresa_ja_existe' ? 'Já existe uma empresa com esse nome.'
      : codigo === 'empresa_mae_invalida' ? 'Essa empresa-mãe não pode ser usada.'
      : 'Não foi possível salvar a empresa.';
  } finally {
    salvando.value = false;
  }
}

async function excluir() {
  const e = editando.value;
  if (!e) return;
  const ok = await confirm(
    `Excluir "${e.nome}"? As contas e os lançamentos dela voltam a ser pessoais, e as empresas filhas ficam sem empresa-mãe. Nenhum lançamento é apagado.`,
  );
  if (!ok) return;
  await store.remover(e.id);
  showForm.value = false;
  await reload();
}
</script>

<template>
    <div class="mx-auto max-w-7xl px-6 py-8 space-y-6">
      <header class="flex items-center justify-between gap-4 flex-wrap">
        <div>
          <h1 class="text-2xl font-semibold tracking-tight">Empresas</h1>
          <p class="text-sm text-m-muted">Finanças separadas por empresa. O que não tem empresa é pessoal.</p>
        </div>
        <div class="flex items-center gap-2">
          <div class="flex items-center gap-1 rounded-xl border border-m-surface-border bg-m-surface-raised px-1 py-1">
            <button class="px-2 py-1 rounded-lg text-m-muted hover:text-m-fg" title="Mês anterior" @click="mudarMes(-1)">‹</button>
            <span class="text-sm font-medium text-m-fg capitalize min-w-[9rem] text-center">{{ mesLabel }}</span>
            <button class="px-2 py-1 rounded-lg text-m-muted hover:text-m-fg" title="Próximo mês" @click="mudarMes(1)">›</button>
          </div>
          <button class="mny-btn-primary" @click="abrirNova">+ Nova Empresa</button>
        </div>
      </header>

      <p v-if="erro" class="mny-card text-sm text-m-expense">{{ erro }}</p>

      <section v-if="loading" class="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
        <div v-for="i in 3" :key="i" class="mny-skeleton h-48 w-full" />
      </section>

      <section v-else class="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
        <article
          v-for="c in cartoes"
          :key="c.empresaId ?? 'pessoal'"
          class="bg-m-surface-raised border border-m-surface-border rounded-2xl p-4 space-y-3 cursor-pointer hover:bg-m-surface-overlay/50 transition-colors"
          @click="abrirEdicao(c.empresaId)"
        >
          <div class="flex items-center gap-2 min-w-0">
            <span
              class="h-10 w-10 rounded-full shrink-0 overflow-hidden border-2 flex items-center justify-center bg-m-surface-overlay text-m-fg font-semibold text-sm"
              :style="{ borderColor: c.cor ?? 'var(--tw-border-opacity, rgb(0 0 0 / .1))' }"
            >
              <img v-if="c.logo" :src="c.logo" alt="" class="h-full w-full object-contain p-0.5 bg-white" />
              <template v-else>{{ c.nome.charAt(0).toUpperCase() }}</template>
            </span>
            <h2 class="font-semibold text-m-fg truncate">{{ c.nome }}</h2>
            <span v-if="c.maeNome" class="text-[10px] uppercase tracking-wide text-m-muted truncate">de {{ c.maeNome }}</span>
            <span v-if="c.qtdPendentes > 0" class="ml-auto shrink-0 text-[10px] font-semibold px-1.5 py-0.5 rounded-md bg-m-lime/20 text-m-fg">
              {{ c.qtdPendentes }} pendente{{ c.qtdPendentes === 1 ? '' : 's' }}
            </span>
          </div>

          <dl class="grid grid-cols-2 gap-x-3 gap-y-2 text-sm">
            <div><dt class="text-[11px] uppercase tracking-wide text-m-muted">Receitas</dt><dd class="font-semibold tabular-nums text-m-income">{{ brl(c.receitas) }}</dd></div>
            <div><dt class="text-[11px] uppercase tracking-wide text-m-muted">Despesas</dt><dd class="font-semibold tabular-nums text-m-expense">{{ brl(Math.abs(Number(c.despesas))) }}</dd></div>
            <div><dt class="text-[11px] uppercase tracking-wide text-m-muted">Resultado</dt><dd class="font-semibold tabular-nums" :class="Number(c.resultado) < 0 ? 'text-m-expense' : 'text-m-fg'">{{ brl(c.resultado) }}</dd></div>
            <div><dt class="text-[11px] uppercase tracking-wide text-m-muted">Saldo das contas</dt><dd class="font-semibold tabular-nums text-m-fg">{{ brl(c.saldoContas) }}</dd></div>
            <div><dt class="text-[11px] uppercase tracking-wide text-m-muted">A receber</dt><dd class="tabular-nums text-m-fg">{{ brl(c.pendentesReceber) }}</dd></div>
            <div><dt class="text-[11px] uppercase tracking-wide text-m-muted">A pagar</dt><dd class="tabular-nums text-m-fg">{{ brl(Math.abs(Number(c.pendentesPagar))) }}</dd></div>
          </dl>

          <div v-if="c.consolidado" class="rounded-xl bg-m-surface-overlay border border-m-surface-border p-3 space-y-1">
            <div class="text-[11px] uppercase tracking-wide text-m-muted">Consolidado do grupo</div>
            <div class="flex justify-between text-sm"><span class="text-m-muted">Resultado</span><span class="font-semibold tabular-nums" :class="Number(c.consolidado.resultado) < 0 ? 'text-m-expense' : 'text-m-fg'">{{ brl(c.consolidado.resultado) }}</span></div>
            <div class="flex justify-between text-sm"><span class="text-m-muted">Saldo das contas</span><span class="font-semibold tabular-nums text-m-fg">{{ brl(c.consolidado.saldoContas) }}</span></div>
            <div class="flex justify-between text-sm"><span class="text-m-muted">A pagar / a receber</span><span class="tabular-nums text-m-fg">{{ brl(Math.abs(Number(c.consolidado.pendentesPagar))) }} / {{ brl(c.consolidado.pendentesReceber) }}</span></div>
          </div>

          <p class="text-[11px] text-m-muted">{{ c.qtdContas }} {{ c.qtdContas === 1 ? 'conta' : 'contas' }}</p>
        </article>
      </section>

      <p v-if="!loading && store.items.length === 0" class="text-sm text-m-muted">
        Nenhuma empresa ainda. Crie a primeira e depois escolha a empresa em cada conta (Contas › Modificar).
      </p>
    </div>

    <Modal :open="showForm" :title="editando ? 'Editar Empresa' : 'Nova Empresa'" @close="showForm = false">
      <form class="space-y-4" @submit.prevent="salvar">
        <label :for="formId + '-nome'" class="block space-y-1">
          <span class="text-xs uppercase tracking-wide text-m-muted">Nome</span>
          <input :id="formId + '-nome'" v-model="nome" required maxlength="120"
                 class="w-full bg-m-surface-overlay border border-m-surface-border rounded-xl px-3 py-2 focus:outline-none focus:ring-2 focus:ring-m-accent/60" />
        </label>
        <div class="flex items-center gap-4">
          <span class="h-16 w-16 rounded-full shrink-0 overflow-hidden border border-m-surface-border bg-m-surface-overlay flex items-center justify-center text-m-muted text-xl font-semibold">
            <img v-if="logo" :src="logo" alt="Logo da empresa" class="h-full w-full object-contain p-1 bg-white" />
            <template v-else>{{ (nome.trim().charAt(0) || '?').toUpperCase() }}</template>
          </span>
          <div class="min-w-0">
            <span class="text-xs uppercase tracking-wide text-m-muted">Logo da empresa</span>
            <div class="flex flex-wrap gap-2 mt-1">
              <button type="button" class="px-3 py-2 rounded-xl text-sm font-medium bg-m-accent hover:bg-m-accent/90 text-white transition-colors" @click="entradaLogo?.click()">
                {{ logo ? 'Trocar logo' : 'Cadastrar logo' }}
              </button>
              <button v-if="logo" type="button" class="px-3 py-2 rounded-xl text-sm text-m-muted hover:text-m-expense" @click="logo = null">Remover</button>
            </div>
            <input ref="entradaLogo" type="file" accept="image/*" class="hidden" @change="escolherLogo" />
          </div>
        </div>
        <div class="grid grid-cols-2 gap-3">
          <label :for="formId + '-cnpj'" class="block space-y-1">
            <span class="text-xs uppercase tracking-wide text-m-muted">CNPJ (opcional)</span>
            <input :id="formId + '-cnpj'" v-model="cnpj" maxlength="18" placeholder="00.000.000/0000-00"
                   class="w-full bg-m-surface-overlay border border-m-surface-border rounded-xl px-3 py-2 tabular-nums focus:outline-none focus:ring-2 focus:ring-m-accent/60" />
          </label>
          <label :for="formId + '-cor'" class="block space-y-1">
            <span class="text-xs uppercase tracking-wide text-m-muted">Cor</span>
            <input :id="formId + '-cor'" v-model="cor" type="color"
                   class="w-full h-[42px] bg-m-surface-overlay border border-m-surface-border rounded-xl px-1 py-1" />
          </label>
        </div>
        <label :for="formId + '-mae'" class="block space-y-1">
          <span class="text-xs uppercase tracking-wide text-m-muted">Empresa-mãe (grupo)</span>
          <select :id="formId + '-mae'" v-model="parentId"
                  class="w-full bg-m-surface-overlay border border-m-surface-border rounded-xl px-3 py-2">
            <option :value="null">— nenhuma —</option>
            <option v-for="e in maesPossiveis" :key="e.id" :value="e.id">{{ e.nome }}</option>
          </select>
        </label>

        <p v-if="erroForm" class="text-sm text-m-expense">{{ erroForm }}</p>

        <div class="flex items-center justify-between gap-2 pt-2">
          <button v-if="editando" type="button" class="px-3 py-2 rounded-xl text-sm text-m-expense hover:bg-m-expense/10" @click="excluir">Excluir</button>
          <span v-else />
          <div class="flex gap-2">
            <button type="button" class="px-3 py-2 rounded-xl text-sm text-m-muted hover:text-m-fg" @click="showForm = false">Cancelar</button>
            <button type="submit" :disabled="salvando" class="mny-btn-primary">
              {{ salvando ? 'Salvando…' : 'Salvar' }}
            </button>
          </div>
        </div>
      </form>
    </Modal>
</template>
