/** @type {import('tailwindcss').Config} */
export default {
  darkMode: 'class',
  content: ['./index.html', './src/**/*.{js,ts,jsx,tsx}'],
  theme: {
    extend: {
      colors: {
        'ink-primary': 'rgb(var(--ink-primary) / <alpha-value>)',
        'ink-secondary': 'rgb(var(--ink-secondary) / <alpha-value>)',
        'ink-muted': 'rgb(var(--ink-muted) / <alpha-value>)',
        'ink-subtle': 'rgb(var(--ink-subtle) / <alpha-value>)',
        'surface-badge': 'rgb(var(--surface-badge) / <alpha-value>)',
        'ink-badge': 'rgb(var(--ink-badge) / <alpha-value>)',
        'border-badge': 'rgb(var(--border-badge) / <alpha-value>)',
      },
      fontFamily: {
        sans: [
          'Inter',
          '-apple-system',
          'BlinkMacSystemFont',
          '"PingFang SC"',
          '"Microsoft YaHei"',
          'sans-serif',
        ],
        mono: ['"JetBrains Mono"', 'Consolas', 'monospace'],
      },
      boxShadow: {
        card: 'var(--shadow-card)',
        'card-hover': 'var(--shadow-card-hover)',
        popover: 'var(--shadow-popover)',
        modal: 'var(--shadow-modal)',
      },
      keyframes: {
        'view-enter': {
          '0%': { opacity: '0', transform: 'translateY(6px)' },
          '100%': { opacity: '1', transform: 'none' },
        },
        'tab-enter': {
          '0%': { opacity: '0', transform: 'translateY(4px)' },
          '100%': { opacity: '1', transform: 'none' },
        },
        'modal-overlay-in': {
          '0%': { opacity: '0' },
          '100%': { opacity: '1' },
        },
        'modal-overlay-out': {
          '0%': { opacity: '1' },
          '100%': { opacity: '0' },
        },
        'modal-content-in': {
          '0%': { opacity: '0', transform: 'translateY(8px) scale(0.97)' },
          '100%': { opacity: '1', transform: 'translateY(0) scale(1)' },
        },
        'modal-content-out': {
          '0%': { opacity: '1', transform: 'translateY(0) scale(1)' },
          '100%': { opacity: '0', transform: 'translateY(4px) scale(0.98)' },
        },
        'drawer-in': {
          '0%': { opacity: '0.6', transform: 'translateX(-100%)' },
          '100%': { opacity: '1', transform: 'translateX(0)' },
        },
        'drawer-out': {
          '0%': { opacity: '1', transform: 'translateX(0)' },
          '100%': { opacity: '0.6', transform: 'translateX(-100%)' },
        },
        'popover-in': {
          '0%': { opacity: '0', transform: 'translateY(-4px) scale(0.97)' },
          '100%': { opacity: '1', transform: 'translateY(0) scale(1)' },
        },
        'popover-out': {
          '0%': { opacity: '1', transform: 'translateY(0) scale(1)' },
          '100%': { opacity: '0', transform: 'translateY(-4px) scale(0.97)' },
        },
        'toast-in': {
          '0%': { opacity: '0', transform: 'translateX(16px) scale(0.97)' },
          '100%': { opacity: '1', transform: 'translateX(0) scale(1)' },
        },
        'toast-out': {
          '0%': { opacity: '1', transform: 'translateX(0) scale(1)' },
          '100%': { opacity: '0', transform: 'translateX(16px) scale(0.97)' },
        },
      },
      animation: {
        'view-enter': 'view-enter 220ms var(--ease-out-expo) backwards',
        'tab-enter': 'tab-enter 180ms var(--ease-out-expo) backwards',
        'modal-overlay-in': 'modal-overlay-in 180ms var(--ease-standard) both',
        'modal-overlay-out': 'modal-overlay-out 150ms var(--ease-standard) both',
        'modal-content-in': 'modal-content-in 220ms var(--ease-out-expo) both',
        'modal-content-out': 'modal-content-out 150ms var(--ease-standard) both',
        'drawer-in': 'drawer-in 240ms var(--ease-out-expo) both',
        'drawer-out': 'drawer-out 180ms var(--ease-standard) both',
        'popover-in': 'popover-in 150ms var(--ease-out-expo) both',
        'popover-out': 'popover-out 120ms var(--ease-standard) both',
        'toast-in': 'toast-in 220ms var(--ease-out-expo) both',
        'toast-out': 'toast-out 180ms var(--ease-standard) both',
      },
    },
  },
  plugins: [],
};
