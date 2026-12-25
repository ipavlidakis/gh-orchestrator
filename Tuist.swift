import ProjectDescription

// Set TUIST_PACKAGE_RESOLUTION_BUILD_PATH to an absolute, checkout-specific build path.
let packageResolutionBuildPath = Environment.packageResolutionBuildPath.getString(default: "")

let tuist = Tuist(
    project: .tuist(
        generationOptions: .options(
            additionalPackageResolutionArguments: packageResolutionBuildPath.isEmpty ? [] : [
                "-derivedDataPath", packageResolutionBuildPath,
                "-clonedSourcePackagesDirPath", "\(packageResolutionBuildPath)/SourcePackages",
            ]
        )
    )
)
