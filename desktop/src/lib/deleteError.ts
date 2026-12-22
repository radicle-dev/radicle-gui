import { InvokeError } from "@app/lib/invoke";

export function deleteErrorMessage(noun: string, error: unknown): string {
  if (error instanceof InvokeError && error.code === "CobError.RequiredRef") {
    return `Changes by others to this ${noun} can only be verified through your copy, so it can't be deleted.`;
  }
  return `Could not delete the ${noun}.`;
}
