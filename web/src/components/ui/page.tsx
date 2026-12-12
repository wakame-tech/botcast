import type * as React from "react";

import { cn } from "@/lib/utils";

const widths = {
	narrow: "max-w-xl",
	default: "max-w-3xl",
	wide: "max-w-4xl",
} as const;

/** 画面の本文。中央寄せで幅を抑え、下は浮くプレイヤーの分を空ける */
export function Page({
	width = "default",
	className,
	children,
}: {
	width?: keyof typeof widths;
	className?: string;
	children: React.ReactNode;
}) {
	return (
		<main
			className={cn(
				"mx-auto px-5 pb-36 pt-16 sm:px-8",
				widths[width],
				className,
			)}
		>
			{children}
		</main>
	);
}
