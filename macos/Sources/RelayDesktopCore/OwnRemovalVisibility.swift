/// A held control appears only for an explicit workspace capability.
public enum OwnRemovalVisibility {
    public static func canShow(_ capabilities: WorkspaceCapabilities?) -> Bool {
        capabilities?.ownUploadRemoval == true
    }
}
