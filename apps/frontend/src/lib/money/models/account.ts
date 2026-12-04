import { z } from 'zod';
import { receiptSchema } from '@/lib/money/models/transaction';

export const accountTypeEnum = z.enum([
  'checking',
  'savings',
  'credit_card',
  'wallet',
  'investment',
  'other',
  // Dinheiro em espécie: pagamento por ela não exige comprovante. No fim, como no
  // banco (ALTER TYPE ADD VALUE acrescenta no fim).
  'cash',
]);
export type AccountType = z.infer<typeof accountTypeEnum>;

export const createAccountSchema = z
  .object({
    name: z.string().trim().min(1).max(120),
    type: accountTypeEnum,
    bankCode: z.string().trim().min(1).max(32).nullish(),
    customIconUrl: z.string().trim().max(500_000).nullish(),
    currentBalance: z.number().finite().default(0),
    freezeBalance: z.boolean().default(false),
    creditLimit: z.number().finite().nullish(),
    closingDay: z.number().int().min(1).max(31).nullish(),
    dueDay: z.number().int().min(1).max(31).nullish(),
    empresaId: z.string().uuid().nullish(),
  })
  .strict();
export type CreateAccountInput = z.infer<typeof createAccountSchema>;

export const updateAccountSchema = createAccountSchema.partial();
export type UpdateAccountInput = z.infer<typeof updateAccountSchema>;

export interface Account {
  id: string;
  name: string;
  type: AccountType;
  bankCode: string | null;
  customIconUrl: string | null;
  currentBalance: string;
  freezeBalance?: boolean;
  creditLimit?: string | null;
  closingDay?: string | null;
  dueDay?: string | null;
  empresaId?: string | null;
  createdAt?: string;
}

export const payInvoiceSchema = z.object({
  amount: z.number().finite().positive(),
  sourceAccountId: z.string().uuid().nullable(),
  categoryId: z.string().uuid(),
  date: z.string().datetime(),
  description: z.string().trim().min(1).max(255).default('Pagamento de Fatura'),
  receipt: receiptSchema.nullable().optional(),
});
export type PayInvoiceInput = z.infer<typeof payInvoiceSchema>;

// Settles an invoice with a transaction that is already in the cash book,
// instead of creating a new one like `payInvoiceSchema` does.
export const linkInvoicePaymentSchema = z
  .object({
    transactionId: z.string().uuid(),
  })
  .strict();
export type LinkInvoicePaymentInput = z.infer<typeof linkInvoicePaymentSchema>;
