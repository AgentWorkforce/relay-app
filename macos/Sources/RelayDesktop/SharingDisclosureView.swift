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
