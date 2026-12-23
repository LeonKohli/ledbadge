//! The GATT server: a table of attributes, and the Attribute Protocol (ATT)
//! with which the phone finds, reads and writes them.

use crate::l2cap::{CID_ATT, L2CAP_HEADER_LEN, Message};
use crate::queue::Queue;
use core::slice;

/// The largest request or response of the badge's own protocol.
pub const PACKET: usize = 64;

/// The largest ATT PDU: a notification, which is an opcode, a handle and a
/// whole packet.
pub const ATT_MTU: usize = 3 + PACKET;
/// Applies until the phone has asked for a larger one.
const DEFAULT_ATT_MTU: usize = 23;

pub const DEVICE_NAME: &[u8; 8] = b"ledbadge";

/// 9bfc000n-ef32-4d55-ae7b-73b33a9f318e, which is sent last byte first.
const fn uuid(n: u8) -> [u8; 16] {
    (0x9bfc_0000_ef32_4d55_ae7b_73b3_3a9f_318e | (n as u128) << 96).to_le_bytes()
}

pub const SERVICE_UUID: [u8; 16] = uuid(1);
const REQUEST_UUID: [u8; 16] = uuid(2);
const RESPONSE_UUID: [u8; 16] = uuid(3);

/// From Bluetooth's "Assigned Numbers".
const GENERIC_ACCESS: [u8; 2] = 0x1800_u16.to_le_bytes();
const GENERIC_ATTRIBUTE: [u8; 2] = 0x1801_u16.to_le_bytes();
const BATTERY_SERVICE: [u8; 2] = 0x180F_u16.to_le_bytes();
const PRIMARY_SERVICE: [u8; 2] = 0x2800_u16.to_le_bytes();
const CHARACTERISTIC: [u8; 2] = 0x2803_u16.to_le_bytes();
const CLIENT_CHARACTERISTIC_CONFIGURATION: [u8; 2] = 0x2902_u16.to_le_bytes();
const DEVICE_NAME_UUID: [u8; 2] = 0x2A00_u16.to_le_bytes();
const SERVICE_CHANGED_UUID: [u8; 2] = 0x2A05_u16.to_le_bytes();
const BATTERY_LEVEL_UUID: [u8; 2] = 0x2A19_u16.to_le_bytes();

/// Characteristic properties, Core Vol 3 Part G 3.3.1.1.
const READ: u8 = 0x02;
const WRITE_WITHOUT_RESPONSE: u8 = 0x04;
const WRITE: u8 = 0x08;
const NOTIFY: u8 = 0x10;
const INDICATE: u8 = 0x20;

struct Attribute {
    /// The specification calls this the attribute type.
    uuid: &'static [u8],
    /// `None` if it can change or not be read.
    value: Option<&'static [u8]>,
}

const fn constant(uuid: &'static [u8], value: &'static [u8]) -> Attribute {
    Attribute { uuid, value: Some(value) }
}

const fn variable(uuid: &'static [u8]) -> Attribute {
    Attribute { uuid, value: None }
}

/// An attribute's handle is its index here plus one. Each characteristic takes
/// two attributes: a declaration, which names the handle and UUID of the other,
/// and the value itself.
///
/// Service Changed is there because an update of the firmware can change this
/// table. Phones that are not paired then read it in every connection, and paired
/// ones when they are told, Core Vol 3 Part G 2.5.2.
///
/// Even so, a new attribute has to go to the end. If the handle of Service Changed
/// itself moves, macOS misses the message and cannot use the badge until it is
/// paired again.
const ATTRIBUTES: &[Attribute] = &[
    constant(&PRIMARY_SERVICE, &GENERIC_ACCESS),
    constant(&CHARACTERISTIC, &declaration::<5>(READ, 3, &DEVICE_NAME_UUID)),
    constant(&DEVICE_NAME_UUID, DEVICE_NAME),
    constant(&PRIMARY_SERVICE, &GENERIC_ATTRIBUTE),
    constant(&CHARACTERISTIC, &declaration::<5>(INDICATE, SERVICE_CHANGED, &SERVICE_CHANGED_UUID)),
    variable(&SERVICE_CHANGED_UUID),
    variable(&CLIENT_CHARACTERISTIC_CONFIGURATION),
    constant(&PRIMARY_SERVICE, &SERVICE_UUID),
    constant(&CHARACTERISTIC, &declaration::<19>(WRITE | WRITE_WITHOUT_RESPONSE, REQUEST, &REQUEST_UUID)),
    variable(&REQUEST_UUID),
    constant(&CHARACTERISTIC, &declaration::<19>(NOTIFY, RESPONSE, &RESPONSE_UUID)),
    variable(&RESPONSE_UUID),
    variable(&CLIENT_CHARACTERISTIC_CONFIGURATION),
    constant(&PRIMARY_SERVICE, &BATTERY_SERVICE),
    constant(&CHARACTERISTIC, &declaration::<5>(READ, BATTERY_LEVEL, &BATTERY_LEVEL_UUID)),
    variable(&BATTERY_LEVEL_UUID),
];

/// Changes with the table (32-bit FNV-1a).
pub const TABLE_HASH: u32 = {
    let mut hash = 0x811C_9DC5;
    let mut i = 0;
    while i < ATTRIBUTES.len() {
        let Attribute { uuid, value } = ATTRIBUTES[i];
        hash = add_to_hash(hash, uuid);
        if let Some(value) = value {
            hash = add_to_hash(hash, value);
        }
        i += 1;
    }
    hash
};

const fn add_to_hash(mut hash: u32, mut bytes: &[u8]) -> u32 {
    while let Some((&byte, rest)) = bytes.split_first() {
        hash = (hash ^ byte as u32).wrapping_mul(0x0100_0193);
        bytes = rest;
    }
    hash
}

const SERVICE_CHANGED: u16 = 6;
/// With an attribute of this kind, often called CCCD, the phone turns the
/// notifications or indications of a value on and off, Core Vol 3 Part G 3.3.3.3.
const SERVICE_CHANGED_CONFIGURATION: u16 = 7;
const REQUEST: u16 = 10;
const RESPONSE: u16 = 12;
const RESPONSE_CONFIGURATION: u16 = 13;
const BATTERY_LEVEL: u16 = 16;

/// The value of a characteristic declaration, Core Vol 3 Part G 3.3.1.
const fn declaration<const N: usize>(properties: u8, value_handle: u16, uuid: &[u8]) -> [u8; N] {
    let mut value = [0; N];
    value[0] = properties;
    [value[1], value[2]] = value_handle.to_le_bytes();
    value.split_at_mut(3).1.copy_from_slice(uuid);
    value
}

/// The first byte of an ATT PDU, Core Vol 3 Part F 3.4.8. The opcode of a
/// response is that of its request plus one.
mod opcode {
    pub const ERROR_RSP: u8 = 0x01;
    pub const EXCHANGE_MTU_REQ: u8 = 0x02;
    pub const FIND_INFORMATION_REQ: u8 = 0x04;
    pub const FIND_BY_TYPE_VALUE_REQ: u8 = 0x06;
    pub const READ_BY_TYPE_REQ: u8 = 0x08;
    pub const READ_REQ: u8 = 0x0A;
    pub const READ_BLOB_REQ: u8 = 0x0C;
    pub const READ_BY_GROUP_TYPE_REQ: u8 = 0x10;
    pub const WRITE_REQ: u8 = 0x12;
    pub const HANDLE_VALUE_NTF: u8 = 0x1B;
    pub const HANDLE_VALUE_IND: u8 = 0x1D;
    pub const WRITE_CMD: u8 = 0x52;
    /// Set in all commands. They get no response.
    pub const COMMAND_FLAG: u8 = 0x40;
}

/// The phone has received an indication.
pub const HANDLE_VALUE_CFM: u8 = 0x1E;

/// Core Vol 3 Part F 3.4.1.1.
#[derive(Clone, Copy)]
enum ErrorCode {
    InvalidHandle = 0x01,
    ReadNotPermitted = 0x02,
    WriteNotPermitted = 0x03,
    InvalidPdu = 0x04,
    /// The phone then pairs by itself, and asks again.
    InsufficientAuthentication = 0x05,
    RequestNotSupported = 0x06,
    InvalidOffset = 0x07,
    AttributeNotFound = 0x0A,
    InvalidAttributeValueLength = 0x0D,
    UnsupportedGroupType = 0x10,
}

/// The handle that caused the error, and the reason.
type Error = (u16, ErrorCode);

pub struct Gatt {
    requests: Queue<[u8; PACKET], 5>,
    att_mtu: usize,
    pub is_encrypted: bool,
    /// Charge in percent.
    pub battery_level: u8,
    service_changed_configuration: [u8; 2],
    response_configuration: [u8; 2],
}

impl Gatt {
    pub const fn new() -> Self {
        Self {
            requests: Queue::new([0; PACKET]),
            att_mtu: DEFAULT_ATT_MTU,
            is_encrypted: false,
            battery_level: 0,
            service_changed_configuration: [0; 2],
            response_configuration: [0; 2],
        }
    }

    pub fn reset(&mut self) {
        self.requests.clear();
        self.att_mtu = DEFAULT_ATT_MTU;
        self.is_encrypted = false;
        self.service_changed_configuration = [0; 2];
        self.response_configuration = [0; 2];
    }

    /// A paired phone may expect that its subscriptions outlast a connection,
    /// Core Vol 3 Part G 3.3.3.3.
    pub fn restore_subscriptions(&mut self) {
        self.service_changed_configuration = [2, 0];
        self.response_configuration = [1, 0];
    }

    /// Tells the phone to read the whole table again.
    pub fn service_changed(&self) -> Message {
        let mut message = self.message();
        message.add(&[opcode::HANDLE_VALUE_IND]);
        message.add([SERVICE_CHANGED, 0x0001, 0xFFFF].map(u16::to_le_bytes).as_flattened());
        message
    }

    pub fn has_room(&self) -> bool {
        self.requests.free() > 0
    }

    pub fn next_request(&mut self) -> Option<[u8; PACKET]> {
        self.requests.pop()
    }

    /// Returns `None` if the phone has not subscribed to the responses, or this
    /// one is too long for its MTU.
    pub fn notification(&self, response: &[u8]) -> Option<Message> {
        let mut message = self.message();
        message.add(&[opcode::HANDLE_VALUE_NTF]);
        message.add(&RESPONSE.to_le_bytes());
        let is_subscribed = self.response_configuration[0] & 1 != 0;
        if !is_subscribed || response.len() > message.room() {
            return None;
        }
        message.add(response);
        Some(message)
    }

    /// Executes an ATT PDU from the phone. Returns the response, if there has
    /// to be one.
    pub fn handle(&mut self, pdu: &[u8]) -> Option<Message> {
        let (&opcode, parameters) = pdu.split_first()?;
        let mut response = self.message();
        response.add(&[opcode.wrapping_add(1)]);
        let result = match opcode {
            opcode::EXCHANGE_MTU_REQ => {
                self.exchange_mtu(parameters, &mut response);
                Ok(())
            }
            opcode::FIND_INFORMATION_REQ => find_information(parameters, &mut response),
            opcode::FIND_BY_TYPE_VALUE_REQ => find_by_type_value(parameters, &mut response),
            opcode::READ_BY_TYPE_REQ => read_by_type(parameters, &mut response),
            opcode::READ_BY_GROUP_TYPE_REQ => read_by_group_type(parameters, &mut response),
            opcode::READ_REQ => self.read(parameters, 0, &mut response),
            opcode::READ_BLOB_REQ => self.read_blob(parameters, &mut response),
            opcode::WRITE_REQ | opcode::WRITE_CMD => self.write(parameters),
            _ => Err((0, ErrorCode::RequestNotSupported)),
        };
        if opcode & opcode::COMMAND_FLAG != 0 {
            return None;
        }
        if let Err((handle, code)) = result {
            response = self.message();
            response.add(&[opcode::ERROR_RSP, opcode]);
            response.add(&handle.to_le_bytes());
            response.add(&[code as u8]);
        }
        Some(response)
    }

    fn message(&self) -> Message {
        Message::to(CID_ATT, L2CAP_HEADER_LEN + self.att_mtu)
    }

    fn exchange_mtu(&mut self, parameters: &[u8], response: &mut Message) {
        response.add(&(ATT_MTU as u16).to_le_bytes());
        if let Ok(phone_mtu) = word(parameters, 0) {
            self.att_mtu = usize::from(phone_mtu).clamp(DEFAULT_ATT_MTU, ATT_MTU);
        }
    }

    fn read(&self, parameters: &[u8], offset: u16, response: &mut Message) -> Result<(), Error> {
        let handle = word(parameters, 0)?;
        let value = match handle {
            BATTERY_LEVEL => slice::from_ref(&self.battery_level),
            SERVICE_CHANGED_CONFIGURATION => &self.service_changed_configuration[..],
            RESPONSE_CONFIGURATION => &self.response_configuration,
            _ => attribute(handle)?.value.ok_or((handle, ErrorCode::ReadNotPermitted))?,
        };
        response.add(value.get(usize::from(offset)..).ok_or((handle, ErrorCode::InvalidOffset))?);
        Ok(())
    }

    /// For values that are longer than one response.
    fn read_blob(&self, parameters: &[u8], response: &mut Message) -> Result<(), Error> {
        self.read(parameters, word(parameters, 2)?, response)
    }

    fn write(&mut self, parameters: &[u8]) -> Result<(), Error> {
        let handle = word(parameters, 0)?;
        let value = parameters.get(2..).unwrap_or(&[]);
        let invalid_length = (handle, ErrorCode::InvalidAttributeValueLength);
        match handle {
            REQUEST | RESPONSE_CONFIGURATION if !self.is_encrypted => {
                Err((handle, ErrorCode::InsufficientAuthentication))
            }
            REQUEST => {
                let mut request = [0; PACKET];
                request.get_mut(..value.len()).ok_or(invalid_length)?.copy_from_slice(value);
                self.requests.push(request);
                Ok(())
            }
            SERVICE_CHANGED_CONFIGURATION | RESPONSE_CONFIGURATION => {
                let &value = value.as_array().ok_or(invalid_length)?;
                if handle == RESPONSE_CONFIGURATION {
                    self.response_configuration = value;
                } else {
                    self.service_changed_configuration = value;
                }
                Ok(())
            }
            _ => {
                attribute(handle)?;
                Err((handle, ErrorCode::WriteNotPermitted))
            }
        }
    }
}

/// Lists handles and UUIDs. The list ends before a UUID of another size.
fn find_information(parameters: &[u8], response: &mut Message) -> Result<(), Error> {
    const UUIDS_OF_16_BITS: u8 = 1;
    const UUIDS_OF_128_BITS: u8 = 2;
    let start = word(parameters, 0)?;
    let end = word(parameters, 2)?;
    let mut size = 0;
    for (handle, attribute) in attributes(start, end)? {
        if size == 0 {
            size = attribute.uuid.len();
            response.add(&[if size == 2 { UUIDS_OF_16_BITS } else { UUIDS_OF_128_BITS }]);
        }
        if attribute.uuid.len() != size || response.room() < 2 + size {
            break;
        }
        response.add(&handle.to_le_bytes());
        response.add(attribute.uuid);
    }
    if size == 0 { Err((start, ErrorCode::AttributeNotFound)) } else { Ok(()) }
}

/// Lists the first and last handle of the services with a given UUID.
fn find_by_type_value(parameters: &[u8], response: &mut Message) -> Result<(), Error> {
    let start = word(parameters, 0)?;
    let end = word(parameters, 2)?;
    let attribute_type = word(parameters, 4)?.to_le_bytes();
    let service_uuid = parameters.get(6..);
    let mut is_found = false;
    for (handle, attribute) in attributes(start, end)? {
        let is_match = attribute_type == PRIMARY_SERVICE
            && attribute.uuid == PRIMARY_SERVICE
            && attribute.value == service_uuid;
        if is_match && response.room() >= 4 {
            is_found = true;
            response.add(&handle.to_le_bytes());
            response.add(&end_of_service(handle).to_le_bytes());
        }
    }
    if is_found { Ok(()) } else { Err((start, ErrorCode::AttributeNotFound)) }
}

/// Lists handles and values of the attributes with a given UUID. The list ends
/// before a value of another size.
fn read_by_type(parameters: &[u8], response: &mut Message) -> Result<(), Error> {
    let start = word(parameters, 0)?;
    let end = word(parameters, 2)?;
    let attribute_type = parameters.get(4..).unwrap_or(&[]);
    let mut size = 0;
    for (handle, attribute) in attributes(start, end)? {
        if attribute.uuid != attribute_type {
            continue;
        }
        let Some(value) = attribute.value else {
            if size == 0 {
                return Err((handle, ErrorCode::ReadNotPermitted));
            }
            break;
        };
        if size == 0 {
            size = 2 + value.len();
            response.add(&[size as u8]);
        }
        if 2 + value.len() != size || response.room() < size {
            break;
        }
        response.add(&handle.to_le_bytes());
        response.add(value);
    }
    if size == 0 { Err((start, ErrorCode::AttributeNotFound)) } else { Ok(()) }
}

/// Lists first handle, last handle and UUID of the services. The list ends
/// before a UUID of another size.
fn read_by_group_type(parameters: &[u8], response: &mut Message) -> Result<(), Error> {
    let start = word(parameters, 0)?;
    let end = word(parameters, 2)?;
    let found = attributes(start, end)?;
    if parameters.get(4..) != Some(&PRIMARY_SERVICE) {
        return Err((start, ErrorCode::UnsupportedGroupType));
    }
    let mut size = 0;
    for (handle, attribute) in found {
        let Some(uuid) = attribute.value.filter(|_| attribute.uuid == PRIMARY_SERVICE) else { continue };
        if size == 0 {
            size = 4 + uuid.len();
            response.add(&[size as u8]);
        }
        if 4 + uuid.len() != size || response.room() < size {
            break;
        }
        response.add(&handle.to_le_bytes());
        response.add(&end_of_service(handle).to_le_bytes());
        response.add(uuid);
    }
    if size == 0 { Err((start, ErrorCode::AttributeNotFound)) } else { Ok(()) }
}

/// The 16-bit parameter at `offset`.
fn word(parameters: &[u8], offset: usize) -> Result<u16, Error> {
    let bytes = parameters.get(offset..).and_then(|bytes| bytes.first_chunk());
    bytes.map(|&bytes| u16::from_le_bytes(bytes)).ok_or((0, ErrorCode::InvalidPdu))
}

fn attribute(handle: u16) -> Result<&'static Attribute, Error> {
    let index = usize::from(handle).checked_sub(1);
    index.and_then(|index| ATTRIBUTES.get(index)).ok_or((handle, ErrorCode::InvalidHandle))
}

/// The attributes from `start` to `end`, inclusive, with their handles.
fn attributes(start: u16, end: u16) -> Result<impl Iterator<Item = (u16, &'static Attribute)>, Error> {
    if start == 0 || start > end {
        return Err((start, ErrorCode::InvalidHandle));
    }
    Ok((1..).zip(ATTRIBUTES).filter(move |(handle, _)| (start..=end).contains(handle)))
}

/// The last handle of the service that starts at `handle`.
fn end_of_service(handle: u16) -> u16 {
    let next =
        (1..).zip(ATTRIBUTES).find(|(other, attribute)| *other > handle && attribute.uuid == PRIMARY_SERVICE);
    next.map_or(ATTRIBUTES.len() as u16, |(other, _)| other - 1)
}
