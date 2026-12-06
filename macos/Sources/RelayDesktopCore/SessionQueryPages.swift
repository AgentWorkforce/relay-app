import Foundation

/// Joins the session query's pages. The core answers one bounded page at a
/// time; the apps keep the first page fresh and add older ones below it as
/// the person scrolls to the end of the chat list.
public enum SessionQueryPages {
    /// `first` followed by what `rest` has that `first` does not, by `key`.
    public static func joined<Row>(_ first: [Row], _ rest: [Row], key: (Row) -> String) -> [Row] {
        var seen = Set<String>()
        return (first + rest).filter { seen.insert(key($0)).inserted }
    }

    /// The first page read again above the older pages already kept: its
    /// rows replace their earlier copies, and every other kept row stays.
    public static func refreshed(uploads: [UploadSession], local: [LocalSession], archived: [String]?,
                                 keptUploads: [UploadSession], keptLocal: [LocalSession], keptArchived: Set<String>?)
        -> (uploads: [UploadSession], local: [LocalSession], archived: Set<String>?) {
        let read = Set(uploads.map(\.id)).union(local.map { $0.uploadKey ?? $0.id })
        let stillArchived = (keptArchived ?? []).subtracting(read)
        return (joined(uploads, keptUploads, key: \.id), joined(local, keptLocal, key: \.id),
                archived.map { stillArchived.union($0) } ?? keptArchived)
    }

    /// An older page added below what is kept. A row already kept wins: the
    /// first page is read again after every change, an older page once.
    public static func extended(uploads: [UploadSession], local: [LocalSession], archived: [String]?,
                                keptUploads: [UploadSession], keptLocal: [LocalSession], keptArchived: Set<String>?)
        -> (uploads: [UploadSession], local: [LocalSession], archived: Set<String>?) {
        (joined(keptUploads, uploads, key: \.id), joined(keptLocal, local, key: \.id),
         archived.map { (keptArchived ?? []).union($0) } ?? keptArchived)
    }
}

extension SessionQueryPage {
    /// This page's answer carrying the joined rows of every page kept.
    public func joined(_ rows: (uploads: [UploadSession], local: [LocalSession], archived: Set<String>?), nextCursor: String?) -> SessionQueryPage {
        SessionQueryPage(archivedKeys: rows.archived.map { $0.sorted() }, candidatesScanned: candidatesScanned, localSessions: rows.local,
                         nextCursor: nextCursor, revision: revision, sessions: rows.uploads, unchanged: unchanged,
                         verificationPending: verificationPending)
    }
}
