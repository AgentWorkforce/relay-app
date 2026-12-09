import AppKit
import RelayDesktopCore
import SwiftUI

/// Compact upload state, with its full wording available on hover and to accessibility.
struct SessionStatusCell: View {
    let state: SessionUploadState
    let stopping: Bool
    var table = false
    var tableLabel: String? = nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let title = tableLabel ?? (stopping ? "Deleting…" : state.iconTitle)
        let detail = stopping ? "Deleting the cloud copy and stopping future uploads" : state.detail
        Group {
            if state == .uploading && !stopping {
                AnimatedUploadActivityGlyph(reduceMotion: reduceMotion)
                    .zoomFrame(width: 16, height: 16)
            } else {
                Image(systemName: stopping ? "stop.circle" : table && state == .uploaded ? "checkmark.circle" : table && state == .local ? "externaldrive" : state.symbol)
                    .foregroundStyle(color)
            }
        }
        .zoomFont(size: 14, weight: .medium)
        .zoomFrame(width: table ? 14 : 28, height: table ? 18 : 28)
        .contentShape(Rectangle())
        .help(table ? title + "\n" + detail : title)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(detail)
    }

    private var color: Color {
        if stopping { return CloudTheme.secondary }
        switch state {
        case .uploaded: return table ? CloudTheme.success : CloudTheme.secondary.opacity(0.8)
        case .local: return table ? CloudTheme.secondary : CloudTheme.secondary.opacity(0.45)
        case .uploading, .preparing, .waiting, .queued: return CloudTheme.primary
        case .paused, .blocked, .stopped, .unknown: return CloudTheme.warning
        case .discovering, .checking: return CloudTheme.secondary
        }
    }
}

struct UploadActivityGlyph: View {
    let frame: UploadActivityFrame

    var body: some View {
        Image(systemName: "arrow.up.circle.fill")
            .foregroundStyle(CloudTheme.secondary.opacity(0.35))
            .overlay {
                Image(systemName: "arrow.up.circle.fill")
                    .foregroundStyle(CloudTheme.primary.opacity(frame.opacity))
                    .mask(alignment: .bottom) {
                        GeometryReader { geometry in
                            Rectangle().frame(height: geometry.size.height * frame.fill)
                                .frame(maxHeight: .infinity, alignment: .bottom)
                        }
                    }
            }
    }
}
