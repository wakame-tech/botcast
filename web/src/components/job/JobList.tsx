import { ErrorState, SkeletonRows } from "@/components/ui/states";
import { cn } from "@/lib/utils";
import { type JobInfo, useJobs } from "@/lib/worker_client";

/** kafru のジョブの状態を日本語にする (知らない値はそのまま) */
const statusLabel = (status: string): { label: string; className: string } => {
	const s = status.toLowerCase();
	if (/progress|running|executing/.test(s))
		return { label: "実行中", className: "text-brand-ink font-medium" };
	if (/wait|pending|queue|scheduled/.test(s))
		return { label: "待機中", className: "text-muted-foreground" };
	if (/complete|success|done/.test(s))
		return { label: "完了", className: "text-foreground/80" };
	if (/fail|error/.test(s))
		return { label: "失敗", className: "text-destructive" };
	return { label: status, className: "text-foreground/80" };
};

const tokens = (job: JobInfo) =>
	job.usage
		? `${job.usage.inputTokens.toLocaleString()} / ${job.usage.outputTokens.toLocaleString()}`
		: "";

/** worker のジョブ一覧 (`GET /jobs`)。新しい順 */
export function JobList() {
	const { data: jobs, isPending, isError, refetch } = useJobs();

	if (isPending) return <SkeletonRows />;
	if (isError)
		return (
			<ErrorState title="ジョブを読み込めませんでした" onRetry={refetch} />
		);
	if (jobs.length === 0)
		return (
			<p className="py-10 text-sm text-muted-foreground">
				まだジョブはありません。
			</p>
		);

	return (
		<table className="w-full border-collapse text-sm">
			<thead>
				<tr className="border-b border-border text-left text-xs text-muted-foreground">
					<th className="py-2 font-normal">ジョブ</th>
					<th className="py-2 font-normal">状態</th>
					<th className="py-2 text-right font-normal">
						トークン (入力 / 出力)
					</th>
				</tr>
			</thead>
			<tbody>
				{[...jobs].reverse().map((job) => {
					const status = statusLabel(job.status);
					return (
						<tr key={job.id} className="border-b border-border last:border-0">
							<td className="py-3 font-mono text-xs text-foreground/80">
								{job.id.replace(/^[^:]+:/, "")}
							</td>
							<td className={cn("py-3", status.className)}>{status.label}</td>
							<td className="py-3 text-right tabular-nums text-muted-foreground">
								{tokens(job)}
							</td>
						</tr>
					);
				})}
			</tbody>
		</table>
	);
}
