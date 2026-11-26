import type { Revision } from "@bindings/cob/patch/Revision";

import type { PatchUserActivity } from "@app/lib/patchActivityContext";
import type { PersonOf } from "@app/lib/people";
import { eachKeyAlone } from "@app/lib/people";

/// What one person contributed to a patch, counted from the revisions in hand.
/// `did` is one key of theirs. `personOf` says whose a key is, by its DID, so
/// that what they did from another device counts too; left out, only `did`
/// counts.
///
/// A revision's discussion holds only real comments — its description is a
/// field of its own — and the same is true of a review's summary versus its
/// code comments, so nothing has to be excluded from either count.
export function patchContributions(
  revisions: Revision[],
  did: string,
  personOf: PersonOf = eachKeyAlone,
): Pick<PatchUserActivity, "revisionCount" | "commentCount" | "reviewCount"> {
  let revisionCount = 0;
  let commentCount = 0;
  let reviewCount = 0;
  const person = personOf(did);
  const theirs = (author: { did: string }) => personOf(author.did) === person;
  for (const rev of revisions) {
    if (theirs(rev.author)) revisionCount += 1;
    for (const comment of rev.discussion ?? []) {
      if (theirs(comment.author)) commentCount += 1;
    }
    for (const review of rev.reviews ?? []) {
      if (theirs(review.author)) reviewCount += 1;
      for (const comment of review.comments ?? []) {
        if (theirs(comment.author)) commentCount += 1;
      }
    }
  }
  return { revisionCount, commentCount, reviewCount };
}
