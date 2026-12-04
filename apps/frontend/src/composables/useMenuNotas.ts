import { ref } from 'vue';

// O botão de menu das Notas mora na barra inferior (BarraPerfil), fora da NotasView: ele só incrementa o pedido,
// e a NotasView reage (abre a gaveta no mobile, recolhe/expande a lateral no desktop).
export const pedidoMenuNotas = ref(0);
export const pedirMenuNotas = () => {
  pedidoMenuNotas.value++;
};
