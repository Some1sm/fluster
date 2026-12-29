/*
 * Copyright (C) 2026 Some1sm
 *
 * This file is part of Fluster.
 *
 * Fluster is free software: you can redistribute it and/or modify it under the
 * terms of the GNU Affero General Public License as published by the Free
 * Software Foundation, either version 3 of the License, or (at your option) any
 * later version.
 *
 * Fluster is distributed in the hope that it will be useful, but WITHOUT ANY
 * WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR
 * A PARTICULAR PURPOSE. See the GNU Affero General Public License for more
 * details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with Fluster. If not, see <https://www.gnu.org/licenses/>.
 */
//! How good the connection to the voice server is.

use std::{
	collections::{HashMap, VecDeque},
	time::{Duration, Instant},
};

use livekit::webrtc::stats::{IceCandidateType, RtcStats};

/// How often it's measured.
pub const INTERVAL: Duration = Duration::from_secs(2);
/// Lost packets are counted over this many measurements, or the number would jump around with every single one.
const WINDOW: usize = 6;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quality {
	/// There and back again, in milliseconds.
	pub ping: Option<f64>,
	/// In percent, of what the others send to us and of what we send. Nothing if there were no packets.
	pub lost_in: Option<f64>,
	pub lost_out: Option<f64>,
	/// How unevenly the packets arrive, in milliseconds.
	pub jitter: Option<f64>,
	/// In kilobits per second.
	pub download: f64,
	pub upload: f64,
	pub route: Option<Route>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
	Udp,
	/// Works through more firewalls, but stutters when packets get lost.
	Tcp,
	/// Through another server.
	Relay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rating {
	Good,
	Medium,
	Bad,
}

impl Quality {
	/// The worse one of both directions.
	pub fn lost(&self) -> Option<f64> {
		match (self.lost_in, self.lost_out) {
			(Some(a), Some(b)) => Some(a.max(b)),
			(a, b) => a.or(b),
		}
	}

	pub fn rating(&self) -> Rating {
		let (ping, lost) = (self.ping.unwrap_or_default(), self.lost().unwrap_or_default());
		match () {
			_ if ping >= 250.0 || lost >= 8.0 => Rating::Bad,
			_ if ping >= 120.0 || lost >= 2.0 => Rating::Medium,
			_ => Rating::Good,
		}
	}
}

/// Packets that made it, and ones that didn't. Counted since the start.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Packets {
	arrived: i64,
	lost: i64,
}

#[derive(Debug, Clone)]
struct Sample {
	at: Instant,
	/// By the number of the stream.
	incoming: HashMap<u32, Packets>,
	outgoing: HashMap<u32, Packets>,
	bytes_in: u64,
	bytes_out: u64,
}

/// WebRTC only counts, so this remembers what the numbers were a moment ago.
#[derive(Default)]
pub struct Meter {
	samples: VecDeque<Sample>,
}

impl Meter {
	/// Takes what WebRTC says about the connection that sends and the one that receives.
	pub fn measure(&mut self, publisher: &[RtcStats], subscriber: &[RtcStats], now: Instant) -> Quality {
		let mut sample = Sample {
			at: now,
			incoming: HashMap::new(),
			outgoing: HashMap::new(),
			bytes_in: 0,
			bytes_out: 0,
		};
		let mut quality = Quality::default();
		let mut sent: HashMap<u32, i64> = HashMap::new();
		let mut lost: HashMap<u32, i64> = HashMap::new();
		let mut jitter: Option<f64> = None;

		for stats in [publisher, subscriber] {
			let selected = stats.iter().find_map(|stat| match stat {
				RtcStats::Transport(stat) => Some(stat.transport.selected_candidate_pair_id.as_str()),
				_ => None,
			});
			for stat in stats {
				match stat {
					RtcStats::InboundRtp(stat) => {
						let packets = Packets {
							arrived: stat.received.packets_received as i64,
							lost: stat.received.packets_lost,
						};
						sample.incoming.insert(stat.stream.ssrc, packets);
						if stat.stream.kind == "audio" && packets.arrived > 0 {
							jitter = Some(jitter.unwrap_or_default().max(stat.received.jitter * 1000.0));
						}
					}
					RtcStats::OutboundRtp(stat) => {
						sent.insert(stat.stream.ssrc, stat.sent.packets_sent as i64);
					}
					// What the server says about our packets.
					RtcStats::RemoteInboundRtp(stat) => {
						lost.insert(stat.stream.ssrc, stat.received.packets_lost);
					}
					RtcStats::CandidatePair(stat) if Some(stat.rtc.id.as_str()) == selected => {
						sample.bytes_in += stat.candidate_pair.bytes_received;
						sample.bytes_out += stat.candidate_pair.bytes_sent;
						let ping = stat.candidate_pair.current_round_trip_time * 1000.0;
						// It's 0 before the first answer, but also if the server is very close.
						if stat.candidate_pair.responses_received > 0 {
							quality.ping = Some(quality.ping.unwrap_or_default().max(ping));
						}
						let ours = stats.iter().find_map(|other| match other {
							RtcStats::LocalCandidate(other)
								if other.rtc.id == stat.candidate_pair.local_candidate_id =>
							{
								Some(&other.local_candidate)
							}
							_ => None,
						});
						if let Some(ours) = ours {
							quality.route = Some(match ours.candidate_type {
								Some(IceCandidateType::Relay) => Route::Relay,
								_ if ours.protocol.eq_ignore_ascii_case("tcp") => Route::Tcp,
								_ => Route::Udp,
							});
						}
					}
					_ => {}
				}
			}
		}
		for (stream, lost) in lost {
			if let Some(sent) = sent.get(&stream) {
				let packets = Packets {
					arrived: sent - lost,
					lost,
				};
				sample.outgoing.insert(stream, packets);
			}
		}

		if let (Some(oldest), Some(newest)) = (self.samples.front(), self.samples.back()) {
			quality.lost_in = percent_lost(&oldest.incoming, &sample.incoming);
			quality.lost_out = percent_lost(&oldest.outgoing, &sample.outgoing);
			let seconds = now.duration_since(newest.at).as_secs_f64().max(0.001);
			let speed = |old: u64, new: u64| new.saturating_sub(old) as f64 * 8.0 / 1000.0 / seconds;
			quality.download = speed(newest.bytes_in, sample.bytes_in);
			quality.upload = speed(newest.bytes_out, sample.bytes_out);
		}
		quality.jitter = jitter;

		self.samples.push_back(sample);
		if self.samples.len() > WINDOW {
			self.samples.pop_front();
		}
		quality
	}
}

/// What was lost between two points in time. Streams that weren't there at both of them don't count.
fn percent_lost(old: &HashMap<u32, Packets>, new: &HashMap<u32, Packets>) -> Option<f64> {
	let mut total = Packets::default();
	for (stream, new) in new {
		if let Some(old) = old.get(stream) {
			total.arrived += (new.arrived - old.arrived).max(0);
			// Goes down when a packet that was given up on arrives after all.
			total.lost += (new.lost - old.lost).max(0);
		}
	}
	let all = total.arrived + total.lost;
	(all > 0).then(|| total.lost as f64 * 100.0 / all as f64)
}

#[cfg(test)]
mod tests {
	use livekit::webrtc::stats::{
		CandidatePairStats, InboundRtpStats, LocalCandidateStats, OutboundRtpStats, RemoteInboundRtpStats,
		TransportStats,
	};

	use super::*;

	fn connection(bytes_in: u64, bytes_out: u64, protocol: &str) -> Vec<RtcStats> {
		let mut transport = TransportStats::default();
		transport.transport.selected_candidate_pair_id = "pair".into();
		let mut pair = CandidatePairStats::default();
		pair.rtc.id = "pair".into();
		pair.candidate_pair.local_candidate_id = "us".into();
		pair.candidate_pair.current_round_trip_time = 0.023;
		pair.candidate_pair.responses_received = 1;
		pair.candidate_pair.bytes_received = bytes_in;
		pair.candidate_pair.bytes_sent = bytes_out;
		let mut unused = CandidatePairStats::default();
		unused.rtc.id = "unused".into();
		unused.candidate_pair.current_round_trip_time = 0.9;
		let mut ours = LocalCandidateStats::default();
		ours.rtc.id = "us".into();
		ours.local_candidate.protocol = protocol.into();
		vec![
			RtcStats::CandidatePair(unused),
			RtcStats::CandidatePair(pair),
			RtcStats::Transport(transport),
			RtcStats::LocalCandidate(ours),
		]
	}

	fn incoming(stream: u32, arrived: u64, lost: i64) -> RtcStats {
		let mut stats = InboundRtpStats::default();
		stats.stream.ssrc = stream;
		stats.stream.kind = "audio".into();
		stats.received.packets_received = arrived;
		stats.received.packets_lost = lost;
		stats.received.jitter = 0.004;
		RtcStats::InboundRtp(stats)
	}

	fn outgoing(stream: u32, sent: u64, lost: i64) -> [RtcStats; 2] {
		let mut ours = OutboundRtpStats::default();
		ours.stream.ssrc = stream;
		ours.sent.packets_sent = sent;
		let mut theirs = RemoteInboundRtpStats::default();
		theirs.stream.ssrc = stream;
		theirs.received.packets_lost = lost;
		[RtcStats::OutboundRtp(ours), RtcStats::RemoteInboundRtp(theirs)]
	}

	#[test]
	fn numbers() {
		let mut meter = Meter::default();
		let start = Instant::now();

		let mut publisher = connection(0, 1000, "udp");
		publisher.extend(outgoing(1, 100, 50));
		let mut subscriber = connection(5000, 0, "udp");
		subscriber.push(incoming(7, 1000, 900));
		let first = meter.measure(&publisher, &subscriber, start);
		assert_eq!(first.ping, Some(23.0));
		assert_eq!(first.route, Some(Route::Udp));
		assert_eq!((first.lost_in, first.lost_out), (None, None));

		// What was lost before doesn't count, and a new stream only counts from now on.
		let mut publisher = connection(0, 26_000, "udp");
		publisher.extend(outgoing(1, 200, 60));
		let mut subscriber = connection(30_000, 0, "udp");
		subscriber.extend([incoming(7, 1099, 901), incoming(8, 5, 500)]);
		let second = meter.measure(&publisher, &subscriber, start + INTERVAL);
		assert_eq!(second.lost_in, Some(1.0));
		assert_eq!(second.lost_out, Some(10.0));
		assert_eq!((second.download, second.upload), (100.0, 100.0));
		assert_eq!(second.jitter, Some(4.0));
		assert_eq!(second.rating(), Rating::Bad);
	}

	#[test]
	fn ratings() {
		let rate = |ping, lost| {
			let quality = Quality {
				ping: Some(ping),
				lost_in: lost,
				..Quality::default()
			};
			quality.rating()
		};
		assert_eq!(rate(20.0, None), Rating::Good);
		assert_eq!(rate(20.0, Some(3.0)), Rating::Medium);
		assert_eq!(rate(180.0, Some(0.0)), Rating::Medium);
		assert_eq!(rate(400.0, Some(0.0)), Rating::Bad);
	}
}
