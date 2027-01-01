Pod::Spec.new do |s|
  s.name = 'MayoliCore'
  s.version = '0.1.0'
  s.summary = 'Mayoli setup client'
  s.license = 'AGPL-3.0-or-later'
  s.author = 'Mayoli'
  s.homepage = 'https://github.com/creolabshq/mayoli'
  s.source = { git: 'https://github.com/creolabshq/mayoli.git' }
  s.platforms = { ios: '16.4' }
  s.swift_version = '5.9'
  s.static_framework = true
  s.dependency 'ExpoModulesCore'
  s.source_files = '*.swift', 'generated/*.swift'
  s.vendored_frameworks = 'MayoliRust.xcframework'
  s.frameworks = 'Accelerate', 'LocalAuthentication', 'NetworkExtension', 'Security'
  s.libraries = 'c++'
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES' }
end
