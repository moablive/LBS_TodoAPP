import { ref } from 'vue';
import { api } from '@/api/client';
import { useAuthStore } from '@/stores/auth';

// Foto de perfil única do dono: é a do MoneyAPP (Configurações → Foto de perfil), lida pelo backend do Todo.
// Fica no módulo para carregar uma vez só e valer em todas as telas; sem vínculo ou sem foto, fica null.
const foto = ref<string | null>(null);
let carregada = false;

export function useFotoPerfil() {
  if (!carregada) {
    carregada = true;
    api
      .get<{ foto: string | null }>('/integrations/moneyapp/foto')
      .then((r) => { foto.value = r.foto; })
      .catch(() => { carregada = false; });
  }
  return { fotoPerfil: foto };
}

// E-mail da conta, lido do JWT do LoginHUB (só para mostrar; a autorização é do backend).
export function emailDoToken(): string {
  try {
    const corpo = useAuthStore().token?.split('.')[1];
    if (!corpo) return '';
    return String(JSON.parse(atob(corpo.replace(/-/g, '+').replace(/_/g, '/'))).email ?? '');
  } catch {
    return '';
  }
}

export function inicialDaConta(): string {
  return (emailDoToken()[0] || '?').toUpperCase();
}
