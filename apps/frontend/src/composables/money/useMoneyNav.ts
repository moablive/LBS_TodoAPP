/**
 * Navegação interna do financeiro (aba Dinheiro), por estado — sem vue-router.
 * Expõe a mesma forma que as telas do MoneyApp usavam (`useRoute().query`,
 * `useRoute().params.type`, `useRouter().push('/contas?nova=1')`), para elas
 * irem para cá quase sem mudança. Os caminhos continuam os do MoneyApp
 * ('/', '/transacoes', '/emprestimos/pagar'...), mas NÃO tocam a URL do navegador.
 */
import { reactive, readonly } from 'vue';

export type MoneyQuery = Record<string, string>;

interface MoneyRouteState {
  path: string;
  query: MoneyQuery;
  params: { type?: string };
  fullPath: string;
}

const state = reactive<MoneyRouteState>({ path: '/', query: {}, params: {}, fullPath: '/' });

function parse(to: string): { path: string; query: MoneyQuery } {
  const [rawPath = '/', rawQuery = ''] = to.split('?');
  const query: MoneyQuery = {};
  new URLSearchParams(rawQuery).forEach((v, k) => { query[k] = v; });
  return { path: rawPath || '/', query };
}

function apply(path: string, query: MoneyQuery): void {
  const m = /^\/emprestimos\/([^/]+)$/.exec(path);
  state.path = path;
  state.query = query;
  state.params = m ? { type: m[1] } : {};
  const qs = new URLSearchParams(query).toString();
  state.fullPath = qs ? `${path}?${qs}` : path;
}

export type MoneyLocation = string | { path?: string; query?: MoneyQuery };

function resolve(to: MoneyLocation): { path: string; query: MoneyQuery } {
  if (typeof to === 'string') return parse(to);
  return { path: to.path ?? state.path, query: to.query ?? {} };
}

const router = {
  push(to: MoneyLocation): void {
    const r = resolve(to);
    apply(r.path, r.query);
  },
  replace(to: MoneyLocation): void {
    const r = resolve(to);
    apply(r.path, r.query);
  },
};

export function useRoute() {
  return readonly(state);
}

export function useRouter() {
  return router;
}
