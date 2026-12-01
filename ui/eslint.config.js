// ESLint flat config for the host UI (MSW-146).
//
// The tree already passes `tsc` and the vitest suite. This gate adds the
// JavaScript and React rules that TypeScript does not check: hook rules, hook
// dependencies, promise handling, and dead or shadowed names. It does not
// reformat the tree; Prettier owns formatting.
//
// typescript-eslint needs the TypeScript 6 API, and the app builds with
// TypeScript 7. package.json therefore aliases `typescript` to
// `@typescript/typescript6` and `@typescript/native` to TypeScript 7, so the
// `tsc` binary stays on 7 while the linter loads the 6 API.
import js from "@eslint/js";
import globals from "globals";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

export default tseslint.config(
  {
    ignores: [
      "dist/**",
      "playwright-report/**",
      "test-results/**",
      "vite.config.ts",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["src/**/*.{ts,tsx}"],
    languageOptions: {
      globals: { ...globals.browser, ...globals.es2022 },
      parserOptions: {
        ecmaFeatures: { jsx: true },
        projectService: true,
        tsconfigRootDir: import.meta.dirname,
      },
    },
    plugins: { "react-hooks": reactHooks },
    rules: {
      ...reactHooks.configs.flat.recommended.rules,
      // A missing dependency silently ships a stale closure. The rule is a
      // warning in the shared config; the gate treats it as an error.
      "react-hooks/exhaustive-deps": "error",
      // An async call that nobody awaits loses its failure. TypeScript does
      // not check this.
      "@typescript-eslint/no-floating-promises": "error",
      "@typescript-eslint/no-misused-promises": ["error", { checksVoidReturn: { attributes: false } }],
    },
  },
  {
    // Tests use the vitest globals through an explicit import.
    files: ["src/**/*.test.{ts,tsx}"],
    languageOptions: { globals: { ...globals.node } },
  },
);
