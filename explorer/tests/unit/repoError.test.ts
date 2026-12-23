import type { RepoRoute } from "@app/views/repos/router";

import { describe, expect, test } from "vitest";

import { ResponseError } from "@http-client/lib/fetcher";
import { handleError } from "@app/views/repos/error";

const node = { hostname: "localhost", port: 8080, scheme: "http" };
const repo = "rad:z3gqcJUoA1n9HaHKufZs5FCSGazv5";
const id = "a64ae9c6d572e0ad906faa9a4a7a8d43f113278c";
const authors = [
  { id: "did:key:z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi" },
];

const issueRoute: RepoRoute = { resource: "repo.issue", node, repo, issue: id };

function responseError(status: number, body: unknown) {
  return new ResponseError("GET", new Response(undefined, { status }), body);
}

describe("handleError", () => {
  test.each([
    { route: issueRoute, kind: "issue" },
    {
      route: { resource: "repo.patch", node, repo, patch: id },
      kind: "patch",
    },
    {
      route: { resource: "repo.release", node, repo, release: id },
      kind: "release",
    },
  ] as { route: RepoRoute; kind: string }[])(
    "404 with unreachable authors says the $kind can't be shown",
    ({ route, kind }) => {
      const error = responseError(404, {
        rid: repo,
        unreachableAuthors: authors,
      });

      expect(handleError(error, route)).toEqual({
        resource: "notFound",
        params: {
          title: `This ${kind} can't be shown`,
          description: `None of the changes to this ${kind} can be verified.`,
          baseUrl: node,
          missing: { kind, id, rid: repo, authors, total: undefined },
        },
      });
    },
  );

  test("404 passes on how many authors there are", () => {
    const error = responseError(404, {
      rid: repo,
      unreachableAuthors: authors,
      unreachableAuthorsTotal: 23,
    });

    expect(handleError(error, issueRoute).params).toMatchObject({
      missing: { kind: "issue", id, rid: repo, authors, total: 23 },
    });
  });

  test("404 for a repo alias takes the repo id from the seed", () => {
    const error = responseError(404, {
      rid: repo,
      unreachableAuthors: authors,
    });
    const route: RepoRoute = { ...issueRoute, repo: "heartwood" };

    expect(handleError(error, route).params).toMatchObject({
      missing: { kind: "issue", rid: repo, authors },
    });
  });

  test.each([
    { route: { resource: "repo.source", node, repo }, on: "the repository" },
    { route: issueRoute, on: "an issue" },
  ] as { route: RepoRoute; on: string }[])(
    "404 for an identity that can't be verified on $on says the repository can't be shown",
    ({ route }) => {
      const error = responseError(404, {
        error: "repository identity can't be verified",
        code: 404,
        rid: repo,
        unreachableAuthors: authors,
        unreachableAuthorsTotal: 23,
      });

      expect(handleError(error, { ...route, repo: "heartwood" })).toEqual({
        resource: "notFound",
        params: {
          title: "This repository can't be shown",
          description: "This seed can't verify the repository's identity.",
          baseUrl: node,
          missing: { kind: "repository", rid: repo, authors, total: 23 },
        },
      });
    },
  );

  test("404 without authors on the repository is not found", () => {
    const error = responseError(404, { error: "Not Found", code: 404 });
    const route: RepoRoute = { resource: "repo.source", node, repo };

    expect(handleError(error, route)).toEqual({
      resource: "notFound",
      params: { title: "Repository not found", baseUrl: node },
    });
  });

  test.each([
    { body: { error: "Not Found", code: 404 }, description: "no authors" },
    { body: { unreachableAuthors: [] }, description: "an empty author list" },
  ])("404 with $description is not found", ({ body }) => {
    expect(handleError(responseError(404, body), issueRoute)).toEqual({
      resource: "notFound",
      params: { title: "Issue not found", baseUrl: node },
    });
  });

  test("503 shows the reason the seed gives", () => {
    const error = responseError(503, {
      error:
        "This seed is being upgraded and can't show issues and patches yet",
      code: 503,
    });

    expect(handleError(error, issueRoute).params).toEqual({
      error,
      title: "This seed can't show this page right now",
      description:
        "This seed is being upgraded and can't show issues and patches yet. You can also select a different seed.",
      baseUrl: node,
    });
  });

  test("503 without a reason suggests trying later", () => {
    const error = responseError(503, "");

    expect(handleError(error, issueRoute).params).toMatchObject({
      title: "This seed can't show this page right now",
      description: "Try again later, or select a different seed.",
    });
  });
});
