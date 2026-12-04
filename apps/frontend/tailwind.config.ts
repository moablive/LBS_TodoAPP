import type { Config } from 'tailwindcss';

/**
 * Tokens do financeiro (aba Dinheiro, ex-MoneyApp). Prefixo `m-` para não colidir com `surface`,
 * `accent`, `primary`, `muted`… do resto do TodoApp. Os valores vêm das variáveis `--m-*`
 * (styles/money.css), que por sua vez apontam para os tokens de tema do TodoApp (--bg, --accent…),
 * então o financeiro troca de tema junto. `color-mix` mantém `bg-m-fg/10` etc. funcionando.
 */
const m = (name: string) => `color-mix(in srgb, var(--m-${name}) calc(<alpha-value> * 100%), transparent)`;

const config: Config = {
  content: ['./index.html', './src/**/*.{vue,ts}'],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        // Deep, premium dark palette. Avoid pure-black; layered grays read
        // better against the accent gradients used in cards and charts.
        brand: {
          50: '#eef6ff',
          100: '#d9eaff',
          200: '#bcdaff',
          300: '#8ec2ff',
          400: '#599fff',
          500: '#3781f9',
          600: '#1f63ee',
          700: '#1a4fd7',
          800: '#1c43ae',
          900: '#1d3c89',
          950: '#162553',
        },
        ink: {
          50: '#f6f7f9',
          100: '#ecedf2',
          200: '#d4d7e2',
          300: '#aeb4c7',
          400: '#828aa6',
          500: '#646b8a',
          600: '#4f5470',
          700: '#41445b',
          800: '#383a4d',
          900: '#1f2030',
          950: '#13131e',
        },
        surface: {
          base: '#121215',
          raised: '#1c1c22',
          overlay: '#272730',
          border: '#333340',
        },
        accent: {
          DEFAULT: '#8b5cf6',
          soft: '#8b5cf622',
        },
        primary: {
          DEFAULT: '#d946ef',
          soft: '#d946ef22',
        },
        'm-surface-base': m('surface-base'),
        'm-surface-raised': m('surface-raised'),
        'm-surface-overlay': m('surface-overlay'),
        'm-surface-border': m('surface-border'),
        'm-fg': m('fg'),
        'm-muted': m('muted'),
        'm-accent': m('accent'),
        'm-accent-soft': 'color-mix(in srgb, var(--m-accent) 12%, transparent)',
        'm-primary': m('primary'),
        'm-primary-soft': 'color-mix(in srgb, var(--m-primary) 12%, transparent)',
        'm-lime': m('lime'),
        'm-lime-fg': '#111113',
        'm-income': m('income'),
        'm-expense': m('expense'),
        'm-alert': m('alert'),
        income: '#22c55e',
        expense: '#ef4444',
        muted: '#7a8499',
      },
      fontFamily: {
        sans: ['Inter', 'ui-sans-serif', 'system-ui', 'sans-serif'],
        display: ['Outfit', 'ui-sans-serif', 'system-ui', 'sans-serif'],
      },
      borderRadius: {
        '2xl': '1.25rem',
        '3xl': '1.75rem',
        '4xl': '2.25rem',
      },
      boxShadow: {
        'card': '0 1px 0 0 rgba(255,255,255,0.04) inset, 0 8px 24px rgba(0,0,0,0.35)',
        'modal': '0 30px 80px rgba(0,0,0,0.55)',
        'm-card': 'var(--m-shadow-card)',
        'm-card-hover': 'var(--m-shadow-card-hover)',
        'm-modal': 'var(--m-shadow-modal)',
        'm-rail': '0 18px 40px -16px rgba(0,0,0,0.55), 0 0 0 1px rgba(255,255,255,0.04) inset',
      },
      backdropBlur: { xs: '2px', md: '12px', xl: '24px' },
      transitionTimingFunction: { smooth: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      keyframes: {
        'fade-in-up': {
          '0%': { opacity: '0', transform: 'translateY(10px)' },
          '100%': { opacity: '1', transform: 'translateY(0)' },
        },
        'blob': {
          '0%': { transform: 'translate(0px, 0px) scale(1)' },
          '33%': { transform: 'translate(30px, -50px) scale(1.1)' },
          '66%': { transform: 'translate(-20px, 20px) scale(0.9)' },
          '100%': { transform: 'translate(0px, 0px) scale(1)' },
        },
        'draw': {
          '0%': { strokeDashoffset: '1' },
          '100%': { strokeDashoffset: '0' },
        },
      },
      animation: {
        'fade-in-up': 'fade-in-up 0.6s cubic-bezier(0.22, 1, 0.36, 1) both',
        'blob': 'blob 7s infinite',
        'draw': 'draw 1.2s cubic-bezier(0.22, 1, 0.36, 1) both',
      }
    },
  },
  plugins: [],
};
export default config;
