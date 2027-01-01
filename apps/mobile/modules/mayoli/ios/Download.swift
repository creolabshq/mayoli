import Foundation

final class Download: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  private let file: FileHandle
  private let received: UInt64
  private let finished = DispatchSemaphore(value: 0)
  private var succeeded = false
  private var session: URLSession!

  init(file path: String) throws {
    if !FileManager.default.fileExists(atPath: path) {
      FileManager.default.createFile(atPath: path, contents: nil)
    }
    file = try FileHandle(forWritingTo: URL(fileURLWithPath: path))
    received = try file.seekToEnd()
    super.init()
    session = URLSession(configuration: .ephemeral, delegate: self, delegateQueue: nil)
  }

  func run(_ url: URL) -> Bool {
    var request = URLRequest(url: url)
    if received > 0 {
      request.setValue("bytes=\(received)-", forHTTPHeaderField: "Range")
    }
    session.dataTask(with: request).resume()
    finished.wait()
    session.finishTasksAndInvalidate()
    return succeeded
  }

  func stop() {
    session.getAllTasks { $0.forEach { task in task.cancel() } }
  }

  func urlSession(
    _: URLSession, dataTask _: URLSessionDataTask, didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    switch (response as? HTTPURLResponse)?.statusCode {
    case 206: completionHandler(.allow)
    case 200: completionHandler((try? file.truncate(atOffset: 0)) == nil ? .cancel : .allow)
    default: completionHandler(.cancel)
    }
  }

  func urlSession(_: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    do {
      try file.write(contentsOf: data)
    } catch {
      dataTask.cancel()
    }
  }

  func urlSession(_: URLSession, task _: URLSessionTask, didCompleteWithError error: Error?) {
    succeeded = error == nil && (try? file.close()) != nil
    finished.signal()
  }
}
