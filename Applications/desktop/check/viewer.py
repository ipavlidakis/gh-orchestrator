"""The synthetic pull request that the viewer of the app check reads."""

import struct
import zlib

AT = "2026-10-10T08:00:00Z"
HEAD = "a" * 40
DONE = set()  # what the mutations of this server changed
POSTED, REPLIED = [], []  # the comments that the app sent
PAGE = {"hasNextPage": False, "endCursor": None}
URL = "https://github.com/fixture/project/pull/1"
LONG = ("This comment is deliberately long, so that the capture shows whether a paragraph wraps inside "
        "its column or runs past the edge of the window: the cache keeps one entry for each branch, "
        "drops it when the branch moves, and never reads it after the repository is removed.")

SOURCE = '''import Foundation

struct BranchCache {
    private var entries: [String: Entry] = [:]

    mutating func store(_ entry: Entry, for branch: String) {
        // Keep the newest entry only.
        entries[branch] = entry
    }

    func entry(for branch: String) -> Entry? {
        entries[branch]
    }
}'''.split("\n")

FILES = [("Sources/BranchCache.swift", "MODIFIED", SOURCE), ("docs/cache.md", "ADDED", ["# Cache", "", LONG])]


def patch(change, lines):
    added = "\n".join("+" + line for line in lines)
    if change == "ADDED":
        return f"@@ -0,0 +1,{len(lines)} @@\n{added}"
    before = "-    var entries: [String: Entry] = [:]"
    old = [" " + line for line in lines[:3]]
    new = [" " + line for line in lines[4:]]
    body = "\n".join(old + [before, "+" + lines[3]] + new)
    return f"@@ -1,{len(lines)} +1,{len(lines)} @@\n{body}"


def patches():
    return [{"filename": path, "sha": "0" * 40, "patch": patch(change, lines)} for path, change, lines in FILES]


def counts(change, lines):
    """The additions and deletions of a file, as `patch` writes it."""
    return (len(lines), 0) if change == "ADDED" else (1, 1)


def picture_of(login):
    """An address of the avatar host. The app asks the loopback server for it."""
    return f"https://avatars.githubusercontent.com/{login}?v=4"


def png(width, height, pixel):
    rows = b"".join(b"\0" + b"".join(pixel(x, y) for x in range(width)) for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def picture(name):
    """A synthetic picture: a head and shoulders on a colour of the name."""
    hue = [(sum(name.encode()) * factor) % 160 + 60 for factor in (7, 13, 29)]

    def pixel(x, y):
        head = (x - 32) ** 2 + (y - 24) ** 2 < 14 ** 2
        shoulders = (x - 32) ** 2 + (y - 68) ** 2 < 28 ** 2
        return bytes([240] * 3 if head or shoulders else hue)

    return png(64, 64, pixel)


def body_picture(path):
    """A synthetic picture of a body: a badge as SVG, else a screen of stripes
    of the size that its name gives."""
    name, _, kind = path.rpartition("/")[2].rpartition(".")
    if kind == "svg":
        return "image/svg+xml", (
            '<svg xmlns="http://www.w3.org/2000/svg" width="92" height="20">'
            '<rect width="92" height="20" rx="3" fill="#555"/><rect x="44" width="48" height="20" rx="3" fill="#3a3"/>'
            f'<text x="8" y="14" font-family="sans-serif" font-size="11" fill="#fff">{name}</text>'
            '<text x="52" y="14" font-family="sans-serif" font-size="11" fill="#fff">passing</text></svg>').encode()
    width, height = (int(side) for side in name.split("x"))

    def pixel(x, y):
        return bytes([40, 90, 160] if y < height // 8 else [200, 205, 212] if (y // 24) % 2 else [246, 248, 250])

    return "image/png", png(width, height, pixel)


def badge(name):
    return (f'<a href="https://github.com/fixture/project/actions"><img alt="{name} passing" '
            f'src="https://camo.githubusercontent.com/fixture/{name}.svg"></a> ')


def shot(name, alt, sides=""):
    return f'<img alt="{alt}" {sides} src="https://private-user-images.githubusercontent.com/fixture/{name}.png">'


# A row of badges with one picture of another host, which the app does not ask for,
# a picture with a stated size, a table of pictures and one wider than the column.
PICTURES = (
    f'<p>{badge("build")}{badge("tests")}{badge("lint")}'
    '<img alt="from another host" src="https://example.com/tracker.png"></p>'
    '<p>' + shot("480x180", "Stated size", 'width="240" height="90"') + '</p>'
    '<table><thead><tr><th>Before</th><th>After</th></tr></thead><tbody><tr>'
    '<td>' + shot("300x200", "Before", 'width="180"') + '</td>'
    '<td>' + shot("301x200", "After", 'width="180"') + '</td>'
    '</tr></tbody></table>'
    f'<p>{shot("1600x280", "Wider than the column")}</p>')


def actor(login):
    return {"login": login, "avatarUrl": picture_of(login), "url": f"https://github.com/{login}"}


def comment(number, author, body, **more):
    return {"id": f"comment-{number}", "body": body, "bodyHTML": f"<p>{body}</p>", "createdAt": AT,
            "lastEditedAt": None, "url": f"{URL}#issuecomment-{number}", "author": actor(author), **more}


LONG_TITLE = "Cache the branch lookups and drop each entry when its branch moves, is renamed or is removed with its repository"

LONG_BRANCH = "feature/cache/drop-each-entry-when-its-branch-moves-is-renamed-or-is-removed-with-its-repository"


def summary(title="Cache the branch lookups"):
    body = "Cache the branch lookups.\n\n- One entry for each branch\n- No read after removal\n\n" + LONG
    html = f"<p>Cache the branch lookups.</p><ul><li>One entry for each branch</li><li>No read after removal</li></ul><p>{LONG}</p>"
    return {"title": title, "body": body, "bodyHTML": html, "state": "CLOSED" if "closed" in DONE else "OPEN",
            "isDraft": False, "isArchived": False, "locked": False, "viewerCanClose": True, "viewerCanReopen": True,
            "createdAt": AT, "author": actor("fixture-author"),
            "viewerCanUpdate": True,
            "headRefName": "branch-cache" if title != LONG_TITLE else LONG_BRANCH, "baseRefName": "main", "additions": sum(counts(change, lines)[0] for _, change, lines in FILES),
            "deletions": sum(counts(change, lines)[1] for _, change, lines in FILES),
            "changedFiles": len(FILES), "mergeable": "MERGEABLE", "mergeStateStatus": "BLOCKED", "reviewDecision": "REVIEW_REQUIRED",
            "commits": {"totalCount": 1},
            "labels": {"nodes": [{"id": "label", "name": "performance", "color": "1d76db"}], "pageInfo": PAGE}}


def activity(mode=None):
    review = comment(2, "reviewer", "Looks right. One question below.", __typename="PullRequestReview", state="COMMENTED")
    commit = {"__typename": "PullRequestCommit", "commit": {
        "oid": HEAD, "messageHeadline": "Cache the branch lookups", "committedDate": AT, "url": URL,
        "author": {"name": "Fixture Author", "avatarUrl": None, "user": None}}}
    if mode == "threads":
        # Blocks of each kind, to see the space between them.
        review["bodyHTML"] = ("<h2>Review notes</h2><table><tbody><tr><td>Cache</td><td>one entry</td></tr></tbody></table>"
                              "<p>Looks right. One question below.</p>"
                              "<details open><summary>Checked</summary><p>Moved and removed branches.</p></details>")
    pushed = {"__typename": "HeadRefForcePushedEvent", "id": "pushed", "createdAt": AT,
              "actor": actor("fixture-author"), "beforeCommit": {"oid": "1" * 40}, "afterCommit": {"oid": HEAD}}
    return {"nodes": [commit, pushed, comment(1, "reviewer", LONG, __typename="IssueComment"), review, *POSTED],
            "pageInfo": PAGE}


def threads(mode=None):
    question = "Should a moved branch drop its entry here? " + LONG
    html = (f"<p>{question}</p>"
            '<div class="highlight highlight-source-swift"><pre><span class="pl-k">let</span> key = branch.name\n'
            'cache.store(entry, for: key)</pre></div>'
            "<p>Suggested change</p><table><tbody>"
            '<tr><td class="blob-num"></td><td class="blob-code-inner blob-code-deletion">entries[branch] = entry</td></tr>'
            '<tr><td class="blob-num"></td><td class="blob-code-inner blob-code-addition">entries[branch.head] = entry</td></tr>'
            "</tbody></table>")
    # A thread stands below the review.
    under = {"pullRequestReview": {"id": "comment-2"}}
    first = comment(3, "reviewer", question, bodyHTML=html, **under)
    # A reaction of the person and one of others only, then the button for more.
    groups = [{"content": content, "viewerHasReacted": mine, "reactors": {"totalCount": count}}
              for content, mine, count in [("THUMBS_UP", True, 2), ("EYES", False, 1)]]
    reply = comment(4, "fixture-author", "Yes, `store` replaces it.",
                    bodyHTML="<p>Yes, <code>store</code> replaces it.</p>",
                    viewerCanReact=True, reactionGroups=groups,
                    viewerDidAuthor=True, viewerCanDelete=True)
    done = {"id": "done", "path": FILES[0][0], "line": 9, "diffSide": "RIGHT", "isResolved": True,
            "viewerCanResolve": False, "viewerCanUnresolve": True, "isOutdated": False,
            "comments": {"nodes": [comment(7, "reviewer", "This lookup can be a constant.", **under)],
                         "pageInfo": PAGE}}
    return {"pageInfo": PAGE, "nodes": [{
        "id": "thread", "path": FILES[0][0], "line": 2, "diffSide": "RIGHT", "isResolved": "resolved" in DONE,
        "viewerCanResolve": "resolved" not in DONE, "viewerCanUnresolve": "resolved" in DONE,
        "isOutdated": False, "viewerCanReply": True,
        "comments": {"nodes": [first, reply, *REPLIED], "pageInfo": PAGE}},
        # A second one only for its capture: it moves what the other cases click.
        *([done] if mode == "threads" else [])]}


def checks():
    runs = [{"__typename": "CheckRun", "id": f"check-{index}", "name": name, "status": "COMPLETED",
             "conclusion": conclusion, "detailsUrl": f"https://github.com/fixture/project/actions/runs/1/job/{index}"}
            for index, (name, conclusion) in enumerate([("build", "SUCCESS"), ("test", "FAILURE")], 1)]
    return {"nodes": [{"commit": {"oid": HEAD, "statusCheckRollup": {
        "state": "FAILURE", "contexts": {"nodes": runs, "pageInfo": PAGE}}}}]}


def requests():
    team = {"__typename": "Team", "id": "team", "teamName": "Core", "slug": "core", "teamAvatarUrl": None,
            "url": "https://github.com/orgs/fixture/teams/core"}
    return {"pageInfo": PAGE, "nodes": [{"id": "request", "asCodeOwner": True, "requestedReviewer": team}]}


def projects():
    project = {"id": "project", "title": "Roadmap", "url": "https://github.com/orgs/fixture/projects/1",
               "closed": False, "viewerCanUpdate": False, "field": None}
    return {"pageInfo": PAGE, "nodes": [
        {"id": "item", "isArchived": False, "fieldValueByName": None, "project": project}]}


def missing_scope(query):
    """What GitHub answers to a token without the scope of the query, or `None`."""
    for field, scope in (("projectItems", "read:project"), ("reviewRequests", "read:org")):
        if field in query and "viewerCanClose" not in query:
            message = f"requires one of the following scopes: ['{scope}']."
            return {"errors": [{"type": "INSUFFICIENT_SCOPES", "message": message}]}
    return None


def revision():
    return {"id": "pull", "baseRefOid": "b" * 40, "headRefOid": HEAD}


def mutation(name, variables):
    """The answer to a mutation of the app."""
    if name == "PRComment":
        POSTED.append(comment(5, "fixture", variables["body"], __typename="IssueComment"))
        return {"data": {"addComment": {"commentEdge": {"node": POSTED[-1]}}}}
    if name == "PRReply":
        REPLIED.append(comment(6, "fixture", variables["body"]))
        return {"data": {"addPullRequestReviewThreadReply": {"comment": REPLIED[-1]}}}
    if name == "PRResolve":
        DONE.add("resolved")
        thread = {"id": variables["id"], "isResolved": True, "viewerCanResolve": False, "viewerCanUnresolve": True}
        return {"data": {"action": {"thread": thread}}}
    if name == "SubmitPullRequestReview":
        given = variables["input"]
        review = comment(7, "fixture", given.get("body", ""), __typename="PullRequestReview", submittedAt=AT,
                         viewerDidAuthor=True, state="APPROVED" if given["event"] == "APPROVE" else "COMMENTED",
                         reviewedCommit={"oid": given["commitOID"]}, comments={"totalCount": 0})
        return {"data": {"addPullRequestReview": {"clientMutationId": given["clientMutationId"],
                                                  "pullRequestReview": review}}}
    if name == "PRLifecycle":  # the capture only closes
        DONE.add("closed")
        status = {"state": "CLOSED", "isDraft": False, "isArchived": False, "locked": False}
        return {"data": {"action": {"pullRequest": {**revision(), **status}}}}
    if name == "PRMerge":
        DONE.add("merged")
        return {"data": {"action": {"pullRequest": {"id": revision()["id"], "state": "MERGED",
                                                    "autoMergeRequest": None}}}}
    DONE.add(variables["input"]["path"])
    return {"data": {"action": {"pullRequest": revision()}}}


def label_choices():
    """The labels of the repository, for the picker of the sidebar."""
    labels = [("label", "performance", "1d76db"), ("bug", "bug", "d73a4a"), ("docs", "documentation", "0075ca")]
    nodes = [{"id": identifier, "name": name, "color": color, "description": None}
             for identifier, name, color in labels]
    return {"data": {"repository": {"labels": {"nodes": nodes, "pageInfo": PAGE}}}}


def reply(query, mode=None):
    """The answer to one `PRViewer` query of the app."""
    pull = revision()
    # The summary counts timeline items too, so it comes first.
    if "viewerCanClose" in query:
        pull.update(summary(LONG_TITLE) if mode == "long" else summary())
        pull["viewerDidAuthor"] = mode == "own"
        if mode in ("mergeable", "mergelost"):
            pull.update(state="MERGED" if "merged" in DONE else "OPEN", mergeStateStatus="CLEAN",
                        isMergeQueueEnabled=False, viewerCanMergeAsAdmin=False, viewerCanEnableAutoMerge=False,
                        repository={"viewerPermission": "WRITE", "squashMergeAllowed": True,
                                    "mergeCommitAllowed": False, "rebaseMergeAllowed": False,
                                    "autoMergeAllowed": False})
        if mode == "pictures":
            pull["bodyHTML"] = PICTURES
        if mode == "picker":
            pull["viewerCanLabel"] = True
    elif "reviews(last: 20)" in query:  # what the app reads before it sends a review
        pull.update(state="OPEN", isArchived=False, locked=False, viewerDidAuthor=mode == "own",
                    repository={"viewerPermission": "WRITE"}, reviews={"nodes": []})
    elif "timelineItems" in query:
        pull["timelineItems"] = activity(mode)
    elif "projectItems" in query:
        pull["projectItems"] = projects()
    elif "reviewRequests" in query:
        pull["reviewRequests"] = requests()
    elif "reviewThreads" in query:
        pull["reviewThreads"] = threads(mode)
    elif "statusCheckRollup" in query:
        pull["commits"] = checks()
    elif "files(" in query:
        nodes = [{"path": path, "additions": counts(change, lines)[0],
                  "deletions": counts(change, lines)[1], "changeType": change,
                  "viewerViewedState": "VIEWED" if path in DONE else "UNVIEWED"} for path, change, lines in FILES]
        pull.update(changedFiles=len(FILES), files={"nodes": nodes, "pageInfo": PAGE})
    return {"data": {"repository": {"pullRequest": pull}}}
