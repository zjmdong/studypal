import SwiftUI

/// Takes the place of the settings while a wake word is recorded.
struct WakeTrainingView: View {
    @ObservedObject var training: WakeTraining
    @EnvironmentObject private var draft: SettingsDraft
    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                CloseButton(label: tr("返回语音设置"), symbol: "chevron.left") { draft.endTraining() }
                Text(tr("录入唤醒词")).font(.title3.weight(.semibold))
                Spacer()
                Picker(tr("要训练的唤醒词"), selection: Binding { training.phrase } set: { training.start($0) }) {
                    ForEach(training.words, id: \.self) { Text(verbatim: $0).tag($0) }
                }
                .labelsHidden().fixedSize()
                .disabled(training.finished)
            }
            .padding(16)
            Spacer()
            VStack(spacing: 14) {
                Text(training.guide).font(.title3).foregroundStyle(.secondary)
                    .multilineTextAlignment(.center).frame(minHeight: 28)
                    .accessibilityAddTraits(.updatesFrequently)
                Text(verbatim: training.phrase).font(.system(size: 44, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.4)
                // What is still to be said, fading out.
                VStack(spacing: 8) {
                    ForEach(training.step..<5, id: \.self) { turn in
                        Text(verbatim: training.phrase).font(.title2).lineLimit(1)
                            .opacity(0.42 - Double(turn - training.step) * 0.1)
                    }
                }
                .frame(height: 140, alignment: .top)
                .accessibilityHidden(true)
            }
            .padding(.horizontal, 40)
            Spacer()
            HStack(spacing: 6) {
                ForEach(1...5, id: \.self) { turn in
                    Capsule().fill(turn < training.step || training.finished ? Color.brandBlue : turn == training.step ? Color.brandBlue.opacity(0.45) : Color.primary.opacity(0.12))
                        .frame(width: 34, height: 5)
                }
                Text(verbatim: "\(training.step) / 5").monospacedDigit().foregroundStyle(.secondary).padding(.leading, 8)
            }
            .accessibilityElement().accessibilityLabel(tr("第 {n} / 5 次", ["n": training.step]))
            .padding(.bottom, 24)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onChange(of: training.guide) { text in
            NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                 userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
        }
    }
}
