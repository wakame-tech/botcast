import { ErrorState, SkeletonRows } from "@/components/ui/states";
import { type JobInfo, type JobStatus, useJobs } from "@/lib/job_client";
import { cn } from "@/lib/utils";

const STATUS: Record<JobStatus, { label: string; className: string }> = {
	queued: { label: "待機中", className: "text-muted-foreground" },
	running: { label: "実行中", className: "text-brand-ink font-medium" },
	succeeded: { label: "完了", className: "text-foreground/80" },
	failed: { label: "失敗", className: "text-destructive" },
};

const KIND: Record<string, string> = {
	generateAudio: "音声の生成",
	generateScript: "台本の生成",
	generateEpisode: "エピソードの生成",
	previewVoice: "声の試聴",
};

const tokens = (job: JobInfo) =>
	job.usage
		? `${job.usage.inputTokens.toLocaleString()} / ${job.usage.outputTokens.toLocaleString()}`
		: "";

/** 自分のジョブの一覧 (CMS の `jobs`)。新しい順 */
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
				{jobs.map((job) => {
					const status = STATUS[job.status] ?? {
						label: job.status,
						className: "text-foreground/80",
					};
					return (
						<tr key={job.id} className="border-b border-border last:border-0">
							<td className="py-3">
								<span className="text-foreground/80">
									{KIND[job.name] ?? job.name}
								</span>
								<span
									className="ml-2 font-mono text-xs text-muted-foreground"
									title={job.error}
								>
									{job.id.replace(/^[^:]+:/, "")}
								</span>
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
