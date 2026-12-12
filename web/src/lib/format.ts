import dayjs from "dayjs";

/** 再生時間 (m:ss)。未設定・0 は --:-- */
export const formatMmss = (seconds: number | null | undefined): string =>
	seconds ? dayjs.duration(seconds, "seconds").format("m:ss") : "--:--";

/** エピソードの日付。今年は月日だけ、去年以前は年も付ける */
export const formatEpisodeDate = (iso: string | null | undefined): string => {
	if (!iso) return "";
	const date = dayjs(iso);
	return date.year() === dayjs().year()
		? date.format("MM/DD")
		: date.format("YYYY/MM/DD");
};

/** 再生位置 (m:ss)。0 秒も出す */
export const formatClock = (seconds: number): string =>
	`${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;
