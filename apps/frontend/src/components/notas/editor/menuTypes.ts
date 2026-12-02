import type { Editor, Range } from '@tiptap/core';
import type { NoteDto } from '@/types/notes';

/** O que o Tiptap entrega ao `command` de um item do menu "/". */
export interface SlashContext {
  editor: Editor;
  range: Range;
}

/** Item do menu de blocos (digitar "/"). `icon` é um SVG inline. */
export interface SlashCommandItem {
  title: string;
  description: string;
  icon?: string;
  command: (ctx: SlashContext) => void;
}

/** Item do menu de links entre notas (digitar "[["). */
export type NoteLinkItem = Pick<NoteDto, 'id' | 'title' | 'icon'>;

/** Contrato que CommandList e NoteLinkList expõem para o teclado do popup. */
export interface MenuRef {
  onKeyDown: (event: KeyboardEvent) => boolean;
}
