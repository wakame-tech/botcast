import type * as React from "react";

import { cn } from "@/lib/utils";

interface FieldProps {
	label: React.ReactNode;
	/** 入力欄の id (label の htmlFor)。無ければ label で包む */
	htmlFor?: string;
	hint?: React.ReactNode;
	error?: React.ReactNode;
	className?: string;
	children: React.ReactNode;
}

/** フォームの 1 項目: ラベル、入力欄、補足、エラーを縦に並べる */
export function Field({
	label,
	htmlFor,
	hint,
	error,
	className,
	children,
}: FieldProps) {
	const content = (
		<>
			<span className="text-sm font-medium">{label}</span>
			{children}
			{hint && <span className="text-xs text-muted-foreground">{hint}</span>}
			{error && <span className="text-xs text-destructive">{error}</span>}
		</>
	);
	if (htmlFor) {
		return (
			<div className={cn("grid gap-1.5", className)}>
				<label htmlFor={htmlFor} className="text-sm font-medium">
					{label}
				</label>
				{children}
				{hint && <span className="text-xs text-muted-foreground">{hint}</span>}
				{error && <span className="text-xs text-destructive">{error}</span>}
			</div>
		);
	}
	// biome-ignore lint/a11y/noLabelWithoutControl: 子に入力欄を置く
	return <label className={cn("grid gap-1.5", className)}>{content}</label>;
}

/** 画面の左上の戻り先のリンクと見出し */
export function PageTitle({
	back,
	children,
	actions,
}: {
	back?: React.ReactNode;
	children: React.ReactNode;
	actions?: React.ReactNode;
}) {
	return (
		<div>
			{back && <div className="text-sm text-muted-foreground">{back}</div>}
			<div className="mt-2 flex flex-wrap items-center gap-3">
				<h1 className="m-0 min-w-0 flex-1 text-2xl font-semibold tracking-tight">
					{children}
				</h1>
				{actions}
			</div>
		</div>
	);
}
