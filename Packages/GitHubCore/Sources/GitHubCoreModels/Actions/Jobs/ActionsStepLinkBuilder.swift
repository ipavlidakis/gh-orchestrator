import Foundation

/// Builds links to individual steps in GitHub Actions job logs.
public enum ActionsStepLinkBuilder {
    /// Returns a link to the step's first log line.
    ///
    /// A step number less than one returns the job URL. A missing job URL returns nil.
    public static func stepURL(jobURL: URL?, stepNumber: Int) -> URL? {
        guard let jobURL else {
            return nil
        }

        guard stepNumber > 0 else {
            return jobURL
        }

        return URL(string: "\(jobURL.absoluteString)#step:\(stepNumber):1")
    }
}
