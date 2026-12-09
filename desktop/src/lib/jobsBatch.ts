import type { Job } from "@bindings/repo/Job";

type Waiter = {
  resolve: (jobs: Job[]) => void;
  reject: (reason: unknown) => void;
};

export function batchJobs(
  lookup: (rid: string, commits: string[]) => Promise<Job[][]>,
): (rid: string, commit: string) => Promise<Job[]> {
  const pending = new Map<string, Map<string, Waiter[]>>();
  return (rid, commit) =>
    new Promise((resolve, reject) => {
      let commits = pending.get(rid);
      if (commits === undefined) {
        const batch = new Map<string, Waiter[]>();
        commits = batch;
        pending.set(rid, batch);
        setTimeout(() => {
          pending.delete(rid);
          const waiters = [...batch.values()];
          new Promise<Job[][]>(resolve =>
            resolve(lookup(rid, [...batch.keys()])),
          )
            .then(jobs => {
              if (jobs.length !== waiters.length) {
                throw new Error(
                  `Asked for the jobs of ${waiters.length} commits, got those of ${jobs.length}`,
                );
              }
              waiters.forEach((ws, i) => ws.forEach(w => w.resolve(jobs[i])));
            })
            .catch((err: unknown) =>
              waiters.flat().forEach(w => w.reject(err)),
            );
        }, 0);
      }
      const waiters = commits.get(commit) ?? [];
      commits.set(commit, waiters);
      waiters.push({ resolve, reject });
    });
}
