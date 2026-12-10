import RelayDesktopCore
import SwiftUI

/// What a person is told before choosing what to share: above the sign-in
/// buttons, and above Settings' upload policy rows. GTK's
/// `sharing_disclosure::disclosure` draws the same points.
struct SharingDisclosureView: View {
    /// The upload policy's detail: `SharingDisclosureCopy.signInPolicy` or
    /// `settingsPolicy`.
    let policy: String
    var foreground: Color = CloudTheme.foreground
    var secondary: Color = CloudTheme.secondary

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(SharingDisclosureCopy.title)
                .zoomFont(.callout, weight: .semibold)
                .foregroundStyle(foreground)
                .accessibilityAddTraits(.isHeader)
            ForEach(SharingDisclosureCopy.points(policy: policy), id: \.self) { point in
                VStack(alignment: .leading, spacing: 2) {
                    Text(point.title)
                        .zoomFont(.footnote, weight: .medium)
                        .foregroundStyle(foreground)
                    Text(point.detail)
                        .zoomFont(.footnote)
                        .foregroundStyle(secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(SharingDisclosureCopy.title)
    }
}

/// The disclosure in sign-in: in full, or, where the core does not offer
/// Skip (a site build, `AppModel.skipOffered`), one line that nothing
/// uploads until chosen over a closed Details holding the heading and
/// every point unchanged. GTK's `sharing_disclosure::sign_in_disclosure`.
struct SignInSharingDisclosure: View {
    /// What sign-in shows: the full disclosure, or a site build's short
    /// line over Details. Either way the points are sign-in's.
    enum Layout: Equatable {
        case full(points: [SharingDisclosureCopy.Point])
        case short(line: String, details: String, points: [SharingDisclosureCopy.Point])
    }

    /// Details is closed until the person opens it.
    static let detailsOpenAtFirst = false

    static func layout(skipOffered: Bool) -> Layout {
        let points = SharingDisclosureCopy.points(policy: SharingDisclosureCopy.signInPolicy)
        return skipOffered
            ? .full(points: points)
            : .short(line: SharingDisclosureCopy.signInPolicyNote, details: SharingDisclosureCopy.details, points: points)
    }

    let skipOffered: Bool
    var foreground: Color = CloudTheme.foreground
    var secondary: Color = CloudTheme.secondary
    @State private var detailsOpen = SignInSharingDisclosure.detailsOpenAtFirst

    var body: some View {
        switch Self.layout(skipOffered: skipOffered) {
        case .full:
            SharingDisclosureView(policy: SharingDisclosureCopy.signInPolicy,
                                  foreground: foreground, secondary: secondary)
        case let .short(line, details, _):
            VStack(alignment: .leading, spacing: 8) {
                Text(line)
                    .zoomFont(.footnote)
                    .foregroundStyle(secondary)
                    .fixedSize(horizontal: false, vertical: true)
                DisclosureGroup(isExpanded: $detailsOpen) {
                    SharingDisclosureView(policy: SharingDisclosureCopy.signInPolicy,
                                          foreground: foreground, secondary: secondary)
                        .zoomPadding(.top, 8)
                } label: {
                    Text(details)
                        .zoomFont(.footnote, weight: .medium)
                        .foregroundStyle(foreground)
                }
                .tint(foreground)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
