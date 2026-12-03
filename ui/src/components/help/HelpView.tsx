import { PageHeader } from "../../components";
import { Term } from "./Term";
import "./help.css";

export type HelpPageKey = "what" | "join" | "rounds" | "reveal" | "recovery";

export const HELP_PAGES: Array<{
  key: HelpPageKey;
  title: string;
  description: string;
}> = [
  {
    key: "what",
    title: "What this app does",
    description: "How separate tracks become one album.",
  },
  {
    key: "join",
    title: "Joining and seeds",
    description: "How people take part, and what they send.",
  },
  {
    key: "rounds",
    title: "Rounds and deadlines",
    description: "How a turn moves, and what a deadline means.",
  },
  {
    key: "reveal",
    title: "The reveal",
    description: "When the names and the album become public.",
  },
  {
    key: "recovery",
    title: "If something goes wrong",
    description: "What to check, and who can help.",
  },
];

const HELP_PAGE_KEYS = HELP_PAGES.map((page) => page.key);

/** The page named by `?help=`, or the first page. */
export function helpPageFromQuery(): HelpPageKey {
  const value = new URLSearchParams(window.location.search).get("help");
  return HELP_PAGE_KEYS.includes(value as HelpPageKey)
    ? (value as HelpPageKey)
    : "what";
}

/**
 * The five short help pages (MSW-165). One screen each, read-only, in the same
 * words as the app. The Help control and the command palette both open here.
 */
export function HelpView({
  page,
  onPage,
}: {
  page: HelpPageKey;
  onPage: (page: HelpPageKey) => void;
}) {
  const current = HELP_PAGES.find((entry) => entry.key === page) ?? HELP_PAGES[0];
  return (
    <div className="view help">
      <nav className="help__nav" aria-label="Help pages">
        {HELP_PAGES.map((entry) => (
          <button
            key={entry.key}
            type="button"
            className={`help__link${entry.key === current.key ? " help__link--active" : ""}`}
            aria-current={entry.key === current.key ? "page" : undefined}
            onClick={() => onPage(entry.key)}
          >
            {entry.title}
          </button>
        ))}
      </nav>
      <article className="help__page" aria-labelledby="help-page-title">
        <PageHeader
          title={current.title}
          description={current.description}
          titleId="help-page-title"
        />
        <div className="help__body" data-help-body>
          {current.key === "what" ? <WhatPage /> : null}
          {current.key === "join" ? <JoinPage /> : null}
          {current.key === "rounds" ? <RoundsPage /> : null}
          {current.key === "reveal" ? <RevealPage /> : null}
          {current.key === "recovery" ? <RecoveryPage /> : null}
        </div>
      </article>
    </div>
  );
}

function WhatPage() {
  return (
    <>
      <p className="help__lead">
        Monsquaz Swap turns separate tracks into one album that nobody made
        alone.
      </p>
      <p>
        People make a <Term term="seed">seed</Term>, from a <Term term="pack">starter pack</Term> if
        the host shares one. Then
        each <Term term="round">round</Term> passes every track to a new person. At the{" "}
        <Term term="reveal">reveal</Term>, the album is out and the credits are public.
      </p>
      <p>
        The host runs the event in this app. Participants use Discord for the
        messages, the files, and the deadlines.
      </p>
      <p>
        The other four pages explain joining, deadlines, the credits, and what
        to do when something goes wrong.
      </p>
    </>
  );
}

function JoinPage() {
  return (
    <>
      <p className="help__lead">
        People join in Discord. The bot sends the instructions and takes the
        files.
      </p>
      <p>
        A person joins by sending one <Term term="seed">seed</Term>. The bot sends a{" "}
        <Term term="pack">starter pack</Term> to each person who asks to join, if the host shares
        one.
      </p>
      <p>
        A valid <Term term="seed">seed</Term> makes a person a participant. A person without a{" "}
        <Term term="round">Round 1</Term> track when joining closes leaves the event and gets one
        message. You can add them
        later as a <Term term="fillIn">fill-in</Term>.
      </p>
      <p>
        A person can leave at any time. The person keeps past credits, and the
        host can invite them back.
      </p>
      <p>
        In a rounds event, the bot asks each person how many tracks they want
        to edit. In a <Term term="queue">queue</Term> event, the{" "}
        <Term term="claimCap" /> is the most tracks one person can claim.
      </p>
    </>
  );
}

function RoundsPage() {
  return (
    <>
      <p className="help__lead">
        A turn has one person, one track, and one deadline.
      </p>
      <p>
        A rounds event counts each <Term term="round">round</Term>.{" "}
        <Term term="round">Round 1</Term> holds every{" "}
        <Term term="seed">seed</Term>. Later{" "}
        <Term term="round">rounds</Term> move each track to a new person.
      </p>
      <p>
        In a <Term term="queue">queue</Term> event, a person claims a track and edits
        it. A <Term term="claimCap" /> sets how many tracks each person claims.
      </p>
      <p>
        The bot sends offers in a <Term term="batch">batch</Term>. On a release day,
        the bot sends two batches.
      </p>
      <p>
        Every offer has a deadline, and every <Term term="round">round</Term> has a
        deadline. A missed deadline waits for the host. The app never moves a track
        that a person holds, unless you turn on auto-skip. An offer that is not claimed in time
        goes to the next person.
      </p>
      <p>
        An <Term term="hole">empty spot</Term> is a turn with no person. The host appoints a{" "}
        <Term term="fillIn">fill-in</Term> to take it.
      </p>
    </>
  );
}

function RevealPage() {
  return (
    <>
      <p className="help__lead">
        The album stays secret until the host starts the{" "}
        <Term term="reveal">reveal</Term>.
      </p>
      <p>
        Before the <Term term="reveal">reveal</Term>, no participant sees who seeded a
        track, who edited it, or the original title, unless you turn on the open
        schedule.
      </p>
      <p>
        At the <Term term="reveal">reveal</Term>, the album is published with the titles,
        the credits, and the comments. The host can hide the names during a
        live stream.
      </p>
      <p>
        After the <Term term="reveal">reveal</Term>, the album and the schedule stay in
        this app. The host can export them.
      </p>
    </>
  );
}

function RecoveryPage() {
  return (
    <>
      <p className="help__lead">
        Most problems have one check and one fix.
      </p>
      <p>
        If a direct message does not arrive, open Discord and check that direct
        messages are on for this server.
      </p>
      <p>
        If an edit does not upload, keep the file and try again. Do not send the
        same track twice.
      </p>
      <p>
        If the bot is offline, open Settings and check the bot key. The app
        tells you when the connection is back.
      </p>
      <p>
        If a turn is stuck, the host can appoint a <Term term="fillIn">fill-in</Term> or
        pass the turn.
      </p>
      <p>
        If you must stop, tell the host. A person can leave without shame and
        keeps past credits.
      </p>
    </>
  );
}
