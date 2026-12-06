import type * as React from "react";

import { Button } from "./button";

/** 読み込み中: 行の形をした薄い灰色 */
export function SkeletonRows({ rows = 3 }: { rows?: number }) {
	return (
		<ul className="m-0 list-none divide-y divide-border p-0" aria-busy="true">
			{Array.from({ length: rows }, (_, i) => (
				<li
					// biome-ignore lint/suspicious/noArrayIndexKey: 並びが変わらない飾り
					key={i}
					className="flex items-center gap-4 py-5"
				>
					<span className="h-3 w-12 rounded bg-muted" />
					<span
						className="h-4 rounded bg-muted"
						style={{ width: `${70 - i * 12}%` }}
					/>
				</li>
			))}
			<span className="sr-only">読み込み中</span>
		</ul>
	);
}

/** 空: 何がここに入るかと、次の一手 */
export function EmptyState({
	title,
	children,
	action,
}: {
	title: string;
	children?: React.ReactNode;
	action?: React.ReactNode;
}) {
	return (
		<div className="py-10">
			<p className="m-0 font-medium">{title}</p>
			{children && (
				<p className="m-0 mt-1 text-sm text-muted-foreground">{children}</p>
			)}
			{action && <div className="mt-5">{action}</div>}
		</div>
	);
}

/** エラー: 何が起きたかと、もう一度 */
export function ErrorState({
	title,
	onRetry,
}: {
	title: string;
	onRetry?: () => void;
}) {
	return (
		<div className="py-10">
			<p className="m-0 font-medium">{title}</p>
			<p className="m-0 mt-1 text-sm text-muted-foreground">
				通信が切れたか、サーバーが応答していません。
			</p>
			{onRetry && (
				<Button variant="outline" className="mt-5" onClick={onRetry}>
					もう一度読み込む
				</Button>
			)}
		</div>
	);
}
