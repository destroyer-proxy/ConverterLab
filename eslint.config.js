import eslint from '@eslint/js'
import tseslint from 'typescript-eslint'

export default tseslint.config(
  { ignores: ['dist/**', 'src-tauri/**', 'release/**'] },
  { files: ['src/**/*.{ts,tsx}', 'vite.config.ts'], extends: [eslint.configs.recommended, ...tseslint.configs.recommended] },
)
