/**
 * Cliente HTTP do financeiro: o mesmo `api` do TodoApp (Bearer do LoginHUB app 4, refresh e
 * logout em 401 configurados em main.ts), com o prefixo `/money`. Os caminhos das telas
 * portadas do MoneyApp ficam como eram ('/transactions', '/accounts'...) e viram `/api/money/...`.
 */
import { api as base } from '@/api-client';

export { ApiError, fileToBase64 } from '@/api-client/client';

const P = '/money';

export const api = {
  get: <T>(p: string) => base.get<T>(P + p),
  getBlob: (p: string) => base.getBlob(P + p),
  post: <T>(p: string, body?: unknown) => base.post<T>(P + p, body),
  put: <T>(p: string, body?: unknown) => base.put<T>(P + p, body),
  patch: <T>(p: string, body?: unknown) => base.patch<T>(P + p, body),
  delete: <T>(p: string) => base.delete<T>(P + p),
};
