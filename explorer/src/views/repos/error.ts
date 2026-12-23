import type {
  CobKind,
  ErrorRoute,
  NotFoundRoute,
} from "@app/lib/router/definitions";
import type { RepoRoute } from "@app/views/repos/router";

import * as z from "zod";

import { ResponseParseError, ResponseError } from "@http-client/lib/fetcher";
import { authorSchema } from "@http-client/lib/shared";

const unverifiableSchema = z.object({
  error: z.string().optional(),
  rid: z.string(),
  unreachableAuthors: z.array(authorSchema),
  unreachableAuthorsTotal: z.number().optional(),
});

const unverifiableIdentity = "repository identity can't be verified";

const unavailableSchema = z.object({ error: z.string() });

function upperFirst(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function handleError(
  error: Error | ResponseParseError | ResponseError,
  route: RepoRoute,
): NotFoundRoute | ErrorRoute {
  if (error instanceof ResponseError && error.status === 404) {
    const cob: { kind: CobKind; id: string } | undefined =
      route.resource === "repo.issue"
        ? { kind: "issue", id: route.issue }
        : route.resource === "repo.patch"
          ? { kind: "patch", id: route.patch }
          : route.resource === "repo.release"
            ? { kind: "release", id: route.release }
            : undefined;
    const unverifiable = unverifiableSchema.safeParse(error.body);
    if (
      unverifiable.success &&
      unverifiable.data.unreachableAuthors.length > 0
    ) {
      const missing = {
        rid: unverifiable.data.rid,
        authors: unverifiable.data.unreachableAuthors,
        total: unverifiable.data.unreachableAuthorsTotal,
      };
      if (!cob || unverifiable.data.error === unverifiableIdentity) {
        return {
          resource: "notFound",
          params: {
            title: "This repository can't be shown",
            description: "This seed can't verify the repository's identity.",
            baseUrl: route.node,
            missing: { kind: "repository", ...missing },
          },
        };
      }
      return {
        resource: "notFound",
        params: {
          title: `This ${cob.kind} can't be shown`,
          description: `None of the changes to this ${cob.kind} can be verified.`,
          baseUrl: route.node,
          missing: { ...cob, ...missing },
        },
      };
    }

    const subject =
      cob?.kind ??
      (route.resource === "repo.commit"
        ? "commit"
        : route.resource === "repo.releases"
          ? "releases"
          : "repository");

    return {
      resource: "notFound",
      params: {
        title: `${upperFirst(subject)} not found`,
        baseUrl: route.node,
      },
    };
  } else if (error instanceof ResponseError && error.status === 503) {
    // The seed is busy, or in the middle of an upgrade. It says which.
    const unavailable = unavailableSchema.safeParse(error.body);
    return {
      resource: "error",
      params: {
        error,
        title: "This seed can't show this page right now",
        description: unavailable.success
          ? `${upperFirst(unavailable.data.error)}. You can also select a different seed.`
          : "Try again later, or select a different seed.",
        baseUrl: route.node,
      },
    };
  } else if (error instanceof ResponseError) {
    return {
      resource: "error",
      params: {
        error,
        title: "Could not load this repository",
        description: "Make sure you are able to connect to the seed:",
        baseUrl: route.node,
      },
    };
  } else if (error instanceof ResponseParseError) {
    return {
      resource: "error",
      params: {
        error,
        title: "Could not parse the request",
        description: error.description,
        baseUrl: route.node,
      },
    };
  } else if (
    error instanceof TypeError &&
    error.message === "Failed to fetch"
  ) {
    return {
      resource: "notFound",
      params: {
        title: "Could not connect to",
        description:
          "The node may be offline or the address may be incorrect.\nSelect a different node to continue.",
        baseUrl: route.node,
      },
    };
  } else {
    return {
      resource: "error",
      params: {
        error,
        title: "Could not load this repository",
        description:
          "You stumbled on an unknown error, we aren’t exactly sure what happened.",
        baseUrl: route.node,
      },
    };
  }
}

export function unreachableError(): NotFoundRoute | ErrorRoute {
  return {
    resource: "error",
    params: {
      error: undefined,
      title: "Could not load this route",
      description:
        "You stumbled on an unknown error, we aren’t exactly sure what happened.",
    },
  };
}
