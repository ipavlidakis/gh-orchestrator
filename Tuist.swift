import ProjectDescription

// Set TUIST_PACKAGE_RESOLUTION_BUILD_PATH to an absolute, checkout-specific path for SourcePackages.
let packageResolutionBuildPath = Environment.packageResolutionBuildPath.getString(default: "")

let tuist = Tuist(
    project: .tuist(
        generationOptions: .options(
            additionalPackageResolutionArguments: packageResolutionBuildPath.isEmpty ? [] : [
                "-clonedSourcePackagesDirPath", "\(packageResolutionBuildPath)/SourcePackages",
            ]
        )
    )
)
