// A request, from a view that links to a branch, to open the branch state
// popover once the branch shows. It is taken by the first badge of that branch
// that renders, so that a later visit doesn't open it again.

let pending: { rid: string; branch: string } | undefined;

export function requestBranchState(rid: string, branch: string) {
  pending = { rid, branch };
}

// Whether the badge of `branch` in `rid` was asked to open, which clears the
// request.
export function takeBranchStateRequest(rid: string, branch: string): boolean {
  if (pending?.rid === rid && pending.branch === branch) {
    pending = undefined;
    return true;
  }
  return false;
}
