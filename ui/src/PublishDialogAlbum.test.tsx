// D-106: the publish dialog asks for an album link only when the reveal ZIP is
// too large to attach. It states the reason and refuses the publish until the
// link is usable.
import type { ComponentProps } from "react";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { PublishDialog } from "./PublishDialog";
import type { RevealAlbumTrack } from "./types";

const MB = 1024 * 1024;

function track(position: number): RevealAlbumTrack {
  return {
    position,
    trackCode: `S${position}AAAA`,
    title: `Title ${position}`,
    seedOwnerId: `user-${position}`,
    seedOwnerName: "Ari",
    credits: [],
    comments: [],
    versions: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 1 },
  };
}

function renderDialog(overrides: Partial<ComponentProps<typeof PublishDialog>> = {}): {
  dialog: HTMLElement;
  onPublish: ReturnType<typeof vi.fn>;
} {
  const onPublish = vi.fn().mockResolvedValue({ published: true, blocked: [] });
  render(
    <PublishDialog
      album={[track(1)]}
      posts={["Night Shift — reveal"]}
      albumBytes={4 * MB}
      uploadLimit={10 * MB}
      onSetTitle={vi.fn().mockResolvedValue(undefined)}
      onPublish={onPublish}
      onClose={() => undefined}
      onReviewTurns={() => undefined}
      {...overrides}
    />,
  );
  return { dialog: screen.getByRole("dialog", { name: "Publish the reveal?" }), onPublish };
}

describe("the album link field", () => {
  it("stays hidden while the album fits the upload limit", () => {
    const { dialog } = renderDialog();
    expect(within(dialog).queryByLabelText("Album link")).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeEnabled();
  });

  // scenario: A large export uses the host choice
  it("shows the reason and refuses the publish without a link", () => {
    const { dialog } = renderDialog({ albumBytes: 12 * MB });
    expect(within(dialog).getByLabelText("Album link")).toBeInTheDocument();
    expect(dialog).toHaveTextContent("The album ZIP is 12 MB.");
    expect(dialog).toHaveTextContent("Discord accepts 10 MB on this server");
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });

  // scenario: A large export uses the host choice
  it("passes the link to the publish", async () => {
    const { dialog, onPublish } = renderDialog({ albumBytes: 12 * MB });
    fireEvent.change(within(dialog).getByLabelText("Album link"), {
      target: { value: "https://example.com/album.zip" },
    });
    const publish = within(dialog).getByRole("button", { name: "Publish reveal" });
    expect(publish).toBeEnabled();
    fireEvent.click(publish);
    await vi.waitFor(() => expect(onPublish).toHaveBeenCalledWith("https://example.com/album.zip"));
  });

  it("warns and refuses a link that is not http or https", () => {
    const { dialog } = renderDialog({ albumBytes: 12 * MB });
    fireEvent.change(within(dialog).getByLabelText("Album link"), {
      target: { value: "example.com/album.zip" },
    });
    expect(dialog).toHaveTextContent("The link must start with http:// or https://.");
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });
});
