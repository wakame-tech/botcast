import { z } from "zod";

export type SerifSection = {
	type: "Serif";
	/** 番組の配役の別名・声 (voices) の slug・旧形式の VOICEVOX のスタイル ID */
	speaker: string;
	text: string;
	/** 口調・感情の指定 (自由文) */
	style?: string;
	/** 直前のセリフに重ねて話し始める位置 (0〜1)。相づち・割り込み・同時に話す */
	overlap_at?: number;
};

export type AudioSection = {
	type: "Audio";
	url: string;
	from?: number;
	to?: number;
	overlap_at?: number;
	/** レイヤ (BGM・DJ の曲など)。本線の下で鳴らし、同じレイヤの次のセクションで入れ替わる。url が空なら止める */
	layer?: string;
	loop?: boolean;
	volume?: number;
	fade_in?: number;
	fade_out?: number;
};

export type Section = SerifSection | AudioSection;

export const ScriptInputSchema = z.object({
	title: z.string(),
	description: z.string(),
	template: z.string(),
});

export type ScriptInput = z.infer<typeof ScriptInputSchema>;
