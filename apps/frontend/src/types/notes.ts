/**
 * Contrato da API de notas (`/api/notes`, `/api/note-folders`, `/api/note-workspaces`,
 * `/api/note-reminders`). As datas chegam como string ISO do JSON — o backend em Rust
 * mantém o mesmo corpo do antigo NotesAPP.
 */

export interface NoteDto {
  id: string;
  userId: string;
  title: string;
  content: string | null;
  folderId: string | null;
  workspaceId: string | null;
  isEvergreen: boolean;
  isFavorite: boolean;
  coverImage: string | null;
  coverPositionY: number;
  icon: string | null;
  /** Lembrete da nota (ISO). */
  remindAt: string | null;
  reminderSentAt: string | null;
  parentId: string | null;
  order: number;
  deletedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

/** Campos graváveis de uma nota; tudo opcional (PATCH parcial). */
export interface UpdateNoteDto {
  title?: string;
  content?: string | null;
  folderId?: string | null;
  parentId?: string | null;
  workspaceId?: string | null;
  isEvergreen?: boolean;
  isFavorite?: boolean;
  coverImage?: string | null;
  coverPositionY?: number;
  icon?: string | null;
  remindAt?: string | null;
  order?: number;
}

export interface FolderDto {
  id: string;
  userId: string;
  name: string;
  parentId: string | null;
  workspaceId: string | null;
  icon: string | null;
  order: number;
  createdAt: string;
}

export interface WorkspaceDto {
  id: string;
  userId: string;
  name: string;
  icon: string | null;
  order: number;
  createdAt: string;
}

/** Aresta do grafo de links entre notas (`GET /notes/links`). */
export interface NoteLinkEdge {
  sourceNoteId: string;
  targetNoteId: string;
}

/** Configuração de avisos das notas (`/note-reminders`). */
export interface NoteReminderSettingsDto {
  notifyPush: boolean;
  notifyTelegram: boolean;
  displayName: string | null;
  dailyDigestEnabled: boolean;
  dailyDigestTime: string;
}
