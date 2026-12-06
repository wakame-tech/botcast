import { defineConfig, presetIcons, presetUno } from "unocss";
import { presetShadcn } from "unocss-preset-shadcn";

/**
 * 配色: ほぼ白 (neutral-50) の紙にほぼ黒 (neutral-900) の文字、罫線は neutral-200。
 * teal-500 (brand) は再生・現在の選択・状態・フォーカスだけに使う。文字の teal は読みやすい teal-700 (brand-ink)
 */
export default defineConfig({
	presets: [
		presetUno(),
		presetIcons(),
		presetShadcn({
			color: {
				base: "neutral",
				light: {
					background: "0 0% 98%",
					foreground: "0 0% 9%",
					card: "0 0% 98%",
					"card-foreground": "0 0% 9%",
					popover: "0 0% 98%",
					"popover-foreground": "0 0% 9%",
					primary: "0 0% 9%",
					"primary-foreground": "0 0% 98%",
					secondary: "0 0% 96.1%",
					"secondary-foreground": "0 0% 9%",
					muted: "0 0% 96.1%",
					"muted-foreground": "0 0% 45.1%",
					accent: "0 0% 96.1%",
					"accent-foreground": "0 0% 9%",
					destructive: "0 72.2% 50.6%",
					"destructive-foreground": "0 0% 98%",
					border: "0 0% 89.8%",
					input: "0 0% 89.8%",
					ring: "173.4 80.4% 40%",
				},
			},
		}),
	],
	theme: {
		colors: {
			brand: {
				DEFAULT: "#14b8a6",
				ink: "#0f766e",
				well: "#f0fdfa",
			},
			warn: "#b45309",
		},
	},
	preflights: [
		{
			getCSS: () => `
*, ::before, ::after { box-sizing: border-box; border-width: 0; border-style: solid; border-color: hsl(var(--border)); }
html, body { overflow-x: clip; }
body { margin: 0; background: hsl(var(--background)); color: hsl(var(--foreground)); }
button, input, select, textarea { font: inherit; color: inherit; }
button { cursor: pointer; background-color: transparent; background-image: none; padding: 0; }
button:disabled { cursor: default; }
body {
	font-family: "Inter", "Hiragino Sans", "Noto Sans JP", system-ui, sans-serif;
	-webkit-font-smoothing: antialiased;
}
a { color: inherit; text-decoration: none; }
:focus-visible { outline: 2px solid hsl(var(--ring)); outline-offset: 2px; }
input:focus-visible, textarea:focus-visible, select:focus-visible { outline-offset: -2px; }
`,
		},
	],
});
